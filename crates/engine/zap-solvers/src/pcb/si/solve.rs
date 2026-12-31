use zap_base::num::Nm;
use zap_base::num::math::ln;

use super::{Impedance, Line, Method, SiError, Source, impedance};

/// The dimension to find.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Unknown {
    Width,
    PairGap,
    CoplanarGap,
}

/// Which impedance has to meet the target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Quantity {
    Single,
    Differential,
    Common,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Target {
    pub quantity: Quantity,
    pub ohms: f64,
}

#[derive(Debug, Clone)]
pub struct Solution {
    pub value: Nm,
    /// The line with the value put in.
    pub line: Line,
    pub impedance: Impedance,
}

/// The field solver is exact to parts in a thousand; closer than this its steps only cost time.
const FIELD_TOLERANCE: f64 = 1e-4;

/// Finds the value of one dimension, between `min` and `max`, for which the line meets the target. What the
/// line holds for that dimension is ignored, except that a gap must be present. Every impedance is monotonic in
/// each of the dimensions, so there is at most one answer; it is exact to 1 nm with a closed form and to
/// 0.01 % of the impedance with the field solver.
///
/// [`Method::Auto`] uses the closed form if its answer lies within the range of the model, else the field
/// solver throughout, never a mixture.
///
/// # Errors
/// [`SiError::Unreachable`] with the impedances at the bounds if the target is not between them,
/// [`SiError::NotInLine`] if the line has no such gap or mode, and the errors of [`impedance`].
pub fn solve(
    line: &Line,
    unknown: Unknown,
    target: Target,
    (min, max): (Nm, Nm),
    method: Method,
) -> Result<Solution, SiError> {
    if !(target.ohms.is_finite() && target.ohms > 0.0) {
        return Err(SiError::geometry("target"));
    }
    if min.0 < 1 || max < min {
        return Err(SiError::geometry("bounds"));
    }
    if method == Method::Auto {
        if let Ok(s) = search(line, unknown, target, (min, max), Method::ClosedForm)
            && s.impedance.within_range()
        {
            return Ok(s);
        }
        return search(line, unknown, target, (min, max), Method::Field);
    }
    search(line, unknown, target, (min, max), method)
}

fn search(
    line: &Line,
    unknown: Unknown,
    target: Target,
    (min, max): (Nm, Nm),
    method: Method,
) -> Result<Solution, SiError> {
    let at = |value: Nm| -> Result<(f64, Solution), SiError> {
        let line = with(line, unknown, value).ok_or_else(|| SiError::not_in_line())?;
        let impedance = impedance(&line, method)?;
        let ohms = match target.quantity {
            Quantity::Single => impedance.single(),
            Quantity::Differential => impedance.differential(),
            Quantity::Common => impedance.common(),
        }
        .ok_or_else(|| SiError::not_in_line())?
        .nominal;
        let solution = Solution {
            value,
            line,
            impedance,
        };
        Ok((ln(ohms / target.ohms), solution))
    };
    let (mut low, mut high) = (at(min)?, at(max)?);
    if (low.0 > 0.0) == (high.0 > 0.0) && low.0 != 0.0 && high.0 != 0.0 {
        let ohms = |miss: f64| target.ohms * zap_base::num::math::exp(miss);
        let (a, b) = (ohms(low.0), ohms(high.0));
        return Err(SiError::unreachable(a.min(b), a.max(b)));
    }
    let close = if low.1.impedance.source == Source::Field {
        FIELD_TOLERANCE
    } else {
        0.0
    };
    // Bisection on a logarithmic scale, with a secant step in between: the secant is quick near the answer, the
    // bisection bounds the number of steps.
    let mut secant = true;
    while high.1.value.0 - low.1.value.0 > 1 && low.0.abs().min(high.0.abs()) > close {
        let (a, b) = (low.1.value, high.1.value);
        let (la, lb) = (ln(a.0 as f64), ln(b.0 as f64));
        let part = if secant { low.0 / (low.0 - high.0) } else { 0.5 };
        secant = !secant;
        let guess = zap_base::num::math::exp(la + (lb - la) * part) as i64;
        let middle = at(Nm(guess.clamp(a.0 + 1, b.0 - 1)))?;
        if (middle.0 > 0.0) == (low.0 > 0.0) {
            low = middle;
        } else {
            high = middle;
        }
    }
    Ok(if low.0.abs() <= high.0.abs() {
        low.1
    } else {
        high.1
    })
}

fn with(line: &Line, unknown: Unknown, value: Nm) -> Option<Line> {
    let mut line = *line;
    match unknown {
        Unknown::Width => line.width = value,
        Unknown::PairGap => *line.pair_gap.as_mut()? = value,
        Unknown::CoplanarGap => *line.coplanar_gap.as_mut()? = value,
    }
    Some(line)
}
