//! Numbers and unit scales, exactly (spec sections 5.1 and 5.4).

use zap_base::num::{Bound, Interval, Limits, Rational};

/// What a unit does with a number written before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scale {
    Linear {
        factor: Bound,
        offset: Bound,
    },
    /// `r * 10^(x / p)`.
    Log {
        per: Bound,
        reference: Bound,
    },
    /// A currency: its scale is an input of the context.
    Rate,
}

impl Scale {
    /// The value of `number` with this unit and prefix. `difference` leaves the offset out.
    pub fn apply(&self, number: Bound, prefix: Bound, difference: bool) -> Option<Bound> {
        let number = number.mul(&prefix);
        match self {
            Scale::Linear { factor, offset } => {
                let value = number.mul(factor);
                Some(if difference { value } else { value.add(offset) })
            }
            Scale::Log { per, reference } => {
                let ln10 = Limits::point(Bound::from(10)).ln();
                let exponent = Limits::point(number).div(&Limits::point(*per)).mul(&ln10);
                exponent.exp().mul(&Limits::point(*reference)).enclosed()
            }
            Scale::Rate => None,
        }
    }
}

/// One approximate number for a narrow interval.
trait Enclosed {
    fn enclosed(&self) -> Option<Bound>;
}

impl Enclosed for Limits {
    fn enclosed(&self) -> Option<Bound> {
        self.point_value()
            .or_else(|| self.is_bounded().then(|| Bound::approx(self.enclosure())))
    }
}

/// The digits of a literal as a number: exact, unless it has more digits than 128 bits hold.
pub fn number(text: &str) -> Bound {
    exact(text).map_or_else(
        || {
            let x: f64 = text.replace('_', "").parse().unwrap_or(0.0);
            Bound::approx(Interval::new(x.next_down(), x.next_up()))
        },
        Bound::Exact,
    )
}

fn exact(text: &str) -> Option<Rational> {
    let text = text.replace('_', "");
    let (digits, exponent) = match text.split_once(['e', 'E']) {
        Some((digits, exponent)) => (digits, exponent.parse::<i32>().ok()?),
        None => (text.as_str(), 0),
    };
    let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));
    let mantissa: i128 = format!("{whole}{fraction}").parse().ok()?;
    let shift = exponent.checked_sub(i32::try_from(fraction.len()).ok()?)?;
    Rational::new(mantissa, 1)?.checked_mul(Rational::pow10(shift)?)
}

#[cfg(test)]
mod tests;
