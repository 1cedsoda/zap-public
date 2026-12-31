//! Forward-mode automatic differentiation with sparse gradients: every residual carries its exact
//! derivative with respect to the solver's unknowns, so Jacobians are analytic without hand-written
//! derivative code per constraint. Gradients are sorted by variable index and never pruned, so the
//! structure (which unknowns a residual touches) is visible even where a derivative happens to be zero.

use core::f64::consts::TAU;
use core::ops::{Add, Div, Mul, Neg, Sub};

use zap_base::num::math;

#[cfg(test)]
mod tests;

/// A value with its gradient: `d` lists `(variable, ∂value/∂variable)` sorted by variable.
#[derive(Clone, Debug, Default)]
pub(crate) struct Ad {
    pub(crate) v: f64,
    pub(crate) d: Vec<(u32, f64)>,
}

/// `ka · a' + kb · b'` as the gradient of a value `v`.
fn lin(a: &Ad, ka: f64, b: &Ad, kb: f64, v: f64) -> Ad {
    let mut d = Vec::with_capacity(a.d.len() + b.d.len());
    let (mut i, mut j) = (0, 0);
    loop {
        match (a.d.get(i), b.d.get(j)) {
            (Some(&(ia, ga)), Some(&(ib, gb))) => {
                if ia < ib {
                    d.push((ia, ka * ga));
                    i += 1;
                } else if ib < ia {
                    d.push((ib, kb * gb));
                    j += 1;
                } else {
                    d.push((ia, ka * ga + kb * gb));
                    i += 1;
                    j += 1;
                }
            }
            (Some(&(ia, ga)), None) => {
                d.push((ia, ka * ga));
                i += 1;
            }
            (None, Some(&(ib, gb))) => {
                d.push((ib, kb * gb));
                j += 1;
            }
            (None, None) => break,
        }
    }
    Ad { v, d }
}

impl Ad {
    pub(crate) fn c(v: f64) -> Ad {
        Ad { v, d: Vec::new() }
    }

    pub(crate) fn var(index: u32, v: f64) -> Ad {
        Ad {
            v,
            d: vec![(index, 1.0)],
        }
    }

    /// The same gradient scaled by `k`, for a new value `v` (the chain rule for a unary function).
    fn chain(&self, k: f64, v: f64) -> Ad {
        Ad {
            v,
            d: self.d.iter().map(|&(i, g)| (i, g * k)).collect(),
        }
    }

    pub(crate) fn sin(&self) -> Ad {
        self.chain(math::cos(self.v), math::sin(self.v))
    }

    pub(crate) fn cos(&self) -> Ad {
        self.chain(-math::sin(self.v), math::cos(self.v))
    }

    /// `|x|` with the derivative of the side the value is on (`+` at zero).
    pub(crate) fn abs(&self) -> Ad {
        if self.v < 0.0 { -self } else { self.clone() }
    }

    /// `s · x` for a constant sign `s`.
    pub(crate) fn signed(&self, s: f64) -> Ad {
        self.chain(s, s * self.v)
    }

    pub(crate) fn atan2(y: &Ad, x: &Ad) -> Ad {
        let r2 = y.v * y.v + x.v * x.v;
        let v = math::atan2(y.v, x.v);
        if r2 > 0.0 {
            lin(y, x.v / r2, x, -y.v / r2, v)
        } else {
            lin(y, 0.0, x, 0.0, v)
        }
    }

    pub(crate) fn hypot(x: &Ad, y: &Ad) -> Ad {
        let h = math::hypot(x.v, y.v);
        if h > 0.0 {
            lin(x, x.v / h, y, y.v / h, h)
        } else {
            lin(x, 0.0, y, 0.0, h)
        }
    }

    /// The angle moved into `[-π, π]` by whole turns; the derivative is unchanged.
    pub(crate) fn wrap_angle(&self) -> Ad {
        let turns = (self.v / TAU).round();
        Ad {
            v: self.v - turns * TAU,
            d: self.d.clone(),
        }
    }
}

impl Neg for &Ad {
    type Output = Ad;
    fn neg(self) -> Ad {
        self.chain(-1.0, -self.v)
    }
}

impl Neg for Ad {
    type Output = Ad;
    fn neg(self) -> Ad {
        -&self
    }
}

fn add(a: &Ad, b: &Ad) -> Ad {
    lin(a, 1.0, b, 1.0, a.v + b.v)
}

fn sub(a: &Ad, b: &Ad) -> Ad {
    lin(a, 1.0, b, -1.0, a.v - b.v)
}

fn mul(a: &Ad, b: &Ad) -> Ad {
    lin(a, b.v, b, a.v, a.v * b.v)
}

/// Division; a zero divisor yields a zero value and gradient instead of infinities, so a degenerate
/// configuration shows up as a residual elsewhere rather than as NaN poisoning the whole system.
fn div(a: &Ad, b: &Ad) -> Ad {
    if b.v.abs() > 0.0 {
        let q = a.v / b.v;
        lin(a, 1.0 / b.v, b, -q / b.v, q)
    } else {
        lin(a, 0.0, b, 0.0, 0.0)
    }
}

macro_rules! binop {
    ($tr:ident, $m:ident, $f:ident) => {
        impl $tr<&Ad> for &Ad {
            type Output = Ad;
            fn $m(self, o: &Ad) -> Ad {
                $f(self, o)
            }
        }
        impl $tr<Ad> for Ad {
            type Output = Ad;
            fn $m(self, o: Ad) -> Ad {
                $f(&self, &o)
            }
        }
        impl $tr<&Ad> for Ad {
            type Output = Ad;
            fn $m(self, o: &Ad) -> Ad {
                $f(&self, o)
            }
        }
        impl $tr<Ad> for &Ad {
            type Output = Ad;
            fn $m(self, o: Ad) -> Ad {
                $f(self, &o)
            }
        }
        impl $tr<f64> for &Ad {
            type Output = Ad;
            fn $m(self, o: f64) -> Ad {
                $f(self, &Ad::c(o))
            }
        }
        impl $tr<f64> for Ad {
            type Output = Ad;
            fn $m(self, o: f64) -> Ad {
                $f(&self, &Ad::c(o))
            }
        }
    };
}

binop!(Add, add, add);
binop!(Sub, sub, sub);
binop!(Mul, mul, mul);
binop!(Div, div, div);

/// A 2D point or vector with differentiable coordinates.
#[derive(Clone, Debug, Default)]
pub(crate) struct P {
    pub(crate) x: Ad,
    pub(crate) y: Ad,
}

impl P {
    pub(crate) fn new(x: Ad, y: Ad) -> P {
        P { x, y }
    }

    pub(crate) fn c(x: f64, y: f64) -> P {
        P::new(Ad::c(x), Ad::c(y))
    }

    pub(crate) fn add(&self, o: &P) -> P {
        P::new(&self.x + &o.x, &self.y + &o.y)
    }

    pub(crate) fn sub(&self, o: &P) -> P {
        P::new(&self.x - &o.x, &self.y - &o.y)
    }

    pub(crate) fn scale(&self, k: &Ad) -> P {
        P::new(&self.x * k, &self.y * k)
    }

    pub(crate) fn scale_f(&self, k: f64) -> P {
        P::new(&self.x * k, &self.y * k)
    }

    pub(crate) fn dot(&self, o: &P) -> Ad {
        &self.x * &o.x + &self.y * &o.y
    }

    /// The z component of the cross product.
    pub(crate) fn cross(&self, o: &P) -> Ad {
        &self.x * &o.y - &self.y * &o.x
    }

    pub(crate) fn norm(&self) -> Ad {
        Ad::hypot(&self.x, &self.y)
    }

    /// The unit vector; the zero vector stays zero.
    pub(crate) fn unit(&self) -> P {
        let n = self.norm();
        P::new(&self.x / &n, &self.y / &n)
    }

    /// Rotated 90° counterclockwise.
    pub(crate) fn perp(&self) -> P {
        P::new(-&self.y, self.x.clone())
    }

    /// Rotated counterclockwise by the angle whose cosine and sine are given.
    pub(crate) fn rot(&self, c: &Ad, s: &Ad) -> P {
        P::new(&self.x * c - &self.y * s, &self.x * s + &self.y * c)
    }

    /// The unit vector at angle `a`.
    pub(crate) fn polar(a: &Ad) -> P {
        P::new(a.cos(), a.sin())
    }

    pub(crate) fn mid(&self, o: &P) -> P {
        self.add(o).scale_f(0.5)
    }

    /// `self + (o − self) · t`.
    pub(crate) fn lerp(&self, o: &P, t: f64) -> P {
        self.add(&o.sub(self).scale_f(t))
    }

    pub(crate) fn coord(&self, axis_x: bool) -> &Ad {
        if axis_x { &self.x } else { &self.y }
    }
}
