//! Relations between fields, written as Zap relations (`total = r_hi.value + r_lo.value`): the compiler
//! keeps a relation that reads fields for propagation and narrows every field it mentions in both
//! directions. The SDK only spells them.

use crate::sdk::path::PathArg;
use crate::sdk::{Q, SdkError};

#[cfg(test)]
mod tests;

/// One operand of a relation: a field by path or a constant.
#[derive(Clone, Debug)]
enum Operand {
    Field(PathArg),
    Const(Q),
}

impl Operand {
    fn text(&self) -> Result<String, SdkError> {
        match self {
            Operand::Field(path) => Ok(path.path()?.to_string()),
            Operand::Const(q) => Ok(format!("({})", q.text()?)),
        }
    }
}

#[derive(Clone, Debug)]
enum Form {
    /// `out = c1*t1 + c2*t2 + offset`.
    Linear {
        terms: Vec<(i32, Operand)>,
        offset: Option<Q>,
    },
    /// `out = scale * f1^e1 * f2^e2`.
    Monomial {
        factors: Vec<(i32, Operand)>,
        scale: Option<Q>,
    },
    Min(Vec<Operand>),
    Max(Vec<Operand>),
    /// `out in <= b` / `out in >= b`.
    AtMost(Operand),
    AtLeast(Operand),
}

/// A relation `out = expression` between fields by path. Paths are relative to where the relation is
/// stated (a component body, a fragment, or the top component).
#[derive(Clone, Debug)]
pub struct Rel {
    out: PathArg,
    form: Form,
}

fn fields<T: Into<PathArg>>(items: impl IntoIterator<Item = T>) -> Vec<Operand> {
    items.into_iter().map(|p| Operand::Field(p.into())).collect()
}

impl Rel {
    fn new(out: impl Into<PathArg>, form: Form) -> Rel {
        Rel {
            out: out.into(),
            form,
        }
    }
    /// `a = b`, for fields of any kind.
    pub fn equal(a: impl Into<PathArg>, b: impl Into<PathArg>) -> Rel {
        Rel::new(
            a,
            Form::Linear {
                terms: vec![(1, Operand::Field(b.into()))],
                offset: None,
            },
        )
    }
    /// `out = Σ terms`.
    pub fn sum<T: Into<PathArg>>(out: impl Into<PathArg>, terms: impl IntoIterator<Item = T>) -> Rel {
        let terms = fields(terms).into_iter().map(|t| (1, t)).collect();
        Rel::new(out, Form::Linear { terms, offset: None })
    }
    /// `out = a - b`.
    pub fn difference(out: impl Into<PathArg>, a: impl Into<PathArg>, b: impl Into<PathArg>) -> Rel {
        let terms = vec![(1, Operand::Field(a.into())), (-1, Operand::Field(b.into()))];
        Rel::new(out, Form::Linear { terms, offset: None })
    }
    /// `out = Σ coefficient·term + offset`; the offset has the dimension of `out`.
    pub fn linear<T: Into<PathArg>>(
        out: impl Into<PathArg>,
        terms: impl IntoIterator<Item = (i32, T)>,
        offset: Q,
    ) -> Rel {
        let terms = terms
            .into_iter()
            .map(|(c, p)| (c, Operand::Field(p.into())))
            .collect();
        Rel::new(
            out,
            Form::Linear {
                terms,
                offset: Some(offset),
            },
        )
    }
    /// `out = Π factors`.
    pub fn product<T: Into<PathArg>>(out: impl Into<PathArg>, factors: impl IntoIterator<Item = T>) -> Rel {
        let factors = fields(factors).into_iter().map(|f| (1, f)).collect();
        Rel::new(out, Form::Monomial { factors, scale: None })
    }
    /// `out = num / den`.
    pub fn quotient(out: impl Into<PathArg>, num: impl Into<PathArg>, den: impl Into<PathArg>) -> Rel {
        let factors = vec![(1, Operand::Field(num.into())), (-1, Operand::Field(den.into()))];
        Rel::new(out, Form::Monomial { factors, scale: None })
    }
    /// `out = k · input` for a constant `k` with its unit (`Rel::scale("i", ..)` is checked by the compiler).
    pub fn scale(out: impl Into<PathArg>, k: Q, input: impl Into<PathArg>) -> Rel {
        let factors = vec![(1, Operand::Field(input.into()))];
        Rel::new(
            out,
            Form::Monomial {
                factors,
                scale: Some(k),
            },
        )
    }
    /// `out = scale · Π factor^exponent`.
    pub fn monomial<T: Into<PathArg>>(
        out: impl Into<PathArg>,
        factors: impl IntoIterator<Item = (i32, T)>,
        scale: Q,
    ) -> Rel {
        let factors = factors
            .into_iter()
            .map(|(e, p)| (e, Operand::Field(p.into())))
            .collect();
        Rel::new(
            out,
            Form::Monomial {
                factors,
                scale: Some(scale),
            },
        )
    }
    pub fn min<T: Into<PathArg>>(out: impl Into<PathArg>, args: impl IntoIterator<Item = T>) -> Rel {
        Rel::new(out, Form::Min(fields(args)))
    }
    pub fn max<T: Into<PathArg>>(out: impl Into<PathArg>, args: impl IntoIterator<Item = T>) -> Rel {
        Rel::new(out, Form::Max(fields(args)))
    }
    /// `a <= b`, written `a in <= b`.
    pub fn le(a: impl Into<PathArg>, b: impl Into<PathArg>) -> Rel {
        Rel::new(a, Form::AtMost(Operand::Field(b.into())))
    }
    /// `a >= b`, written `a in >= b`.
    pub fn ge(a: impl Into<PathArg>, b: impl Into<PathArg>) -> Rel {
        Rel::new(a, Form::AtLeast(Operand::Field(b.into())))
    }

    /// The relation as a Zap statement.
    pub fn text(&self) -> Result<String, SdkError> {
        let out = self.out.path()?.to_string();
        let expression = match &self.form {
            Form::Linear { terms, offset } => {
                let mut text = String::new();
                for (coefficient, term) in terms {
                    let operand = term.text()?;
                    let magnitude = coefficient.unsigned_abs();
                    let factor = if magnitude == 1 {
                        operand
                    } else {
                        format!("{magnitude} * {operand}")
                    };
                    match (text.is_empty(), *coefficient < 0) {
                        (true, false) => text = factor,
                        (true, true) => text = format!("-{factor}"),
                        (false, false) => text = format!("{text} + {factor}"),
                        (false, true) => text = format!("{text} - {factor}"),
                    }
                }
                if let Some(offset) = offset {
                    let constant = Operand::Const(offset.clone()).text()?;
                    text = if text.is_empty() {
                        constant
                    } else {
                        format!("{text} + {constant}")
                    };
                }
                if text.is_empty() { "0".to_owned() } else { text }
            }
            Form::Monomial { factors, scale } => {
                let mut numerator = Vec::new();
                let mut denominator = Vec::new();
                if let Some(scale) = scale {
                    numerator.push(Operand::Const(scale.clone()).text()?);
                }
                for (exponent, factor) in factors {
                    let operand = factor.text()?;
                    let power = exponent.unsigned_abs();
                    let text = if power == 1 {
                        operand
                    } else {
                        format!("{operand}^{power}")
                    };
                    if *exponent > 0 {
                        numerator.push(text);
                    } else if *exponent < 0 {
                        denominator.push(text);
                    }
                }
                let mut text = if numerator.is_empty() {
                    "1".to_owned()
                } else {
                    numerator.join(" * ")
                };
                for d in denominator {
                    text = format!("{text} / {d}");
                }
                text
            }
            Form::Min(args) | Form::Max(args) => {
                let name = if matches!(self.form, Form::Min(_)) {
                    "min"
                } else {
                    "max"
                };
                let args = args.iter().map(Operand::text).collect::<Result<Vec<_>, _>>()?;
                // The compiler's `min`/`max` take two arguments; more nest.
                let mut iter = args.into_iter().rev();
                let last = iter.next().unwrap_or_default();
                iter.fold(last, |acc, a| format!("{name}({a}, {acc})"))
            }
            Form::AtMost(b) => return Ok(format!("{out} in <= {}", b.text()?)),
            Form::AtLeast(b) => return Ok(format!("{out} in >= {}", b.text()?)),
        };
        Ok(format!("{out} = {expression}"))
    }
}
