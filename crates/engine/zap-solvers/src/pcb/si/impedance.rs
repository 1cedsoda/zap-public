use zap_base::num::math::sqrt;
use zap_base::num::{Interval, Nm};

use super::model::closed_form;
use super::{Excursion, Line, Model, SPEED_OF_LIGHT, SiError, field};

/// How to evaluate a line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, PartialOrd, Ord, Hash)]
pub enum Method {
    /// The closed form where one covers the line within its range, else the field solver.
    #[default]
    Auto,
    /// The closed form, also outside its range (the result says so).
    ClosedForm,
    Field,
}

/// What produced a result.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Source {
    Model(Model),
    Field,
}

/// The propagating modes: one of a single trace, two of a symmetric pair.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Modes<T> {
    Single(T),
    Pair { even: T, odd: T },
}

impl<T> Modes<T> {
    pub fn map<U>(self, mut f: impl FnMut(T) -> U) -> Modes<U> {
        match self {
            Modes::Single(m) => Modes::Single(f(m)),
            Modes::Pair { even, odd } => Modes::Pair {
                even: f(even),
                odd: f(odd),
            },
        }
    }
}

/// A value with the interval its method guarantees. Outside the range of a model nothing is guaranteed: the
/// interval is all positive numbers.
#[derive(Debug, Clone, Copy)]
pub struct Band {
    pub nominal: f64,
    pub range: Interval,
}

impl Band {
    fn new(nominal: f64, error: Option<f64>) -> Band {
        Band {
            nominal,
            range: match error {
                Some(e) => Interval::new(nominal / (1.0 + e), nominal * (1.0 + e)),
                None => Interval::at_least(0.0),
            },
        }
    }

    fn scaled(self, factor: f64) -> Band {
        Band {
            nominal: self.nominal * factor,
            range: self.range.mul(&Interval::point(factor)),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Mode {
    /// Characteristic impedance in ohm, of one trace against ground.
    pub impedance: Band,
    /// Effective relative permittivity.
    pub er_effective: f64,
    /// Seconds per metre.
    pub delay_per_metre: Band,
}

impl Mode {
    /// Seconds a signal takes for the length.
    pub fn delay(&self, length: Nm) -> Band {
        self.delay_per_metre.scaled(length.0 as f64 * 1e-9)
    }
}

/// The evaluation of a line.
#[derive(Debug, Clone)]
pub struct Impedance {
    pub source: Source,
    pub modes: Modes<Mode>,
    /// Where the line leaves the range of the model; empty when the bands hold.
    pub excursions: Vec<Excursion>,
}

impl Impedance {
    /// The impedance of a single trace.
    pub fn single(&self) -> Option<Band> {
        match self.modes {
            Modes::Single(m) => Some(m.impedance),
            Modes::Pair { .. } => None,
        }
    }

    /// The differential impedance of a pair: twice the odd-mode impedance.
    pub fn differential(&self) -> Option<Band> {
        match self.modes {
            Modes::Single(_) => None,
            Modes::Pair { odd, .. } => Some(odd.impedance.scaled(2.0)),
        }
    }

    /// The common-mode impedance of a pair: half the even-mode impedance.
    pub fn common(&self) -> Option<Band> {
        match self.modes {
            Modes::Single(_) => None,
            Modes::Pair { even, .. } => Some(even.impedance.scaled(0.5)),
        }
    }

    /// The mode a signal travels in: the odd one of a pair, which is driven differentially.
    pub fn signal_mode(&self) -> &Mode {
        match &self.modes {
            Modes::Single(m) => m,
            Modes::Pair { odd, .. } => odd,
        }
    }

    pub fn within_range(&self) -> bool {
        self.excursions.is_empty()
    }
}

/// Evaluates a line.
///
/// # Errors
/// [`SiError::Geometry`] for a malformed line; [`SiError::NoModel`] if a closed form is asked for and none
/// covers the cross-section.
pub fn impedance(line: &Line, method: Method) -> Result<Impedance, SiError> {
    line.check()?;
    match method {
        Method::ClosedForm => by_model(line).ok_or_else(|| SiError::no_model()),
        Method::Field => by_field(line),
        Method::Auto => match by_model(line).filter(Impedance::within_range) {
            Some(result) => Ok(result),
            None => by_field(line),
        },
    }
}

fn result(
    source: Source,
    modes: Modes<(f64, f64)>,
    errors: Option<(f64, f64)>,
    excursions: Vec<Excursion>,
) -> Impedance {
    Impedance {
        source,
        modes: modes.map(|(z, er)| Mode {
            impedance: Band::new(z, errors.map(|e| e.0)),
            er_effective: er,
            delay_per_metre: Band::new(sqrt(er) / SPEED_OF_LIGHT, errors.map(|e| e.1)),
        }),
        excursions,
    }
}

fn by_model(line: &Line) -> Option<Impedance> {
    let (model, modes) = closed_form(line)?;
    let info = model.info();
    let excursions = model.excursions(line);
    let errors = excursions
        .is_empty()
        .then_some((info.impedance_error, info.delay_error));
    Some(result(Source::Model(model), modes, errors, excursions))
}

fn by_field(line: &Line) -> Result<Impedance, SiError> {
    let c = field::capacitance(&line.section())?;
    let modes = match (&c.with[..], &c.air[..]) {
        ([a, b], [a0, b0]) => {
            // The section is symmetric, the matrix so up to rounding.
            let of = |sign: f64| {
                field::mode(
                    0.5 * (a[0] + b[1]) + sign * a[1],
                    0.5 * (a0[0] + b0[1]) + sign * a0[1],
                )
            };
            Modes::Pair {
                even: of(1.0),
                odd: of(-1.0),
            }
        }
        (a, a0) => Modes::Single(field::mode(a[0][0], a0[0][0])),
    };
    Ok(result(Source::Field, modes, Some((c.error, c.error)), Vec::new()))
}
