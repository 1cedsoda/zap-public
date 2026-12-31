//! A minimal unsigned big integer for exact comparisons between decimals and floats. Only what the crate needs:
//! no division, no signed values. Limbs are little-endian `u32` without trailing zeros.

use core::cmp::Ordering;

#[cfg(test)]
mod tests;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Big {
    limbs: Vec<u32>,
}

impl Big {
    pub(crate) fn zero() -> Big {
        Big { limbs: Vec::new() }
    }

    pub(crate) fn from_u128(mut v: u128) -> Big {
        let mut limbs = Vec::new();
        while v != 0 {
            limbs.push(v as u32);
            v >>= 32;
        }
        Big { limbs }
    }

    pub(crate) fn is_zero(&self) -> bool {
        self.limbs.is_empty()
    }

    fn trim(mut self) -> Big {
        while self.limbs.last() == Some(&0) {
            self.limbs.pop();
        }
        self
    }

    pub(crate) fn mul_small(&self, factor: u32) -> Big {
        let mut limbs = Vec::with_capacity(self.limbs.len() + 1);
        let mut carry: u64 = 0;
        for &limb in &self.limbs {
            let t = u64::from(limb) * u64::from(factor) + carry;
            limbs.push(t as u32);
            carry = t >> 32;
        }
        limbs.push(carry as u32);
        Big { limbs }.trim()
    }

    pub(crate) fn mul(&self, other: &Big) -> Big {
        if self.is_zero() || other.is_zero() {
            return Big::zero();
        }
        let mut limbs = vec![0u32; self.limbs.len() + other.limbs.len()];
        for (i, &a) in self.limbs.iter().enumerate() {
            let mut carry: u64 = 0;
            for (j, &b) in other.limbs.iter().enumerate() {
                let t = u64::from(a) * u64::from(b) + u64::from(limbs[i + j]) + carry;
                limbs[i + j] = t as u32;
                carry = t >> 32;
            }
            let mut k = i + other.limbs.len();
            while carry != 0 {
                let t = u64::from(limbs[k]) + carry;
                limbs[k] = t as u32;
                carry = t >> 32;
                k += 1;
            }
        }
        Big { limbs }.trim()
    }

    #[cfg(test)]
    pub(crate) fn add(&self, other: &Big) -> Big {
        let n = self.limbs.len().max(other.limbs.len());
        let mut limbs = Vec::with_capacity(n + 1);
        let mut carry: u64 = 0;
        for i in 0..n {
            let a = u64::from(self.limbs.get(i).copied().unwrap_or(0));
            let b = u64::from(other.limbs.get(i).copied().unwrap_or(0));
            let t = a + b + carry;
            limbs.push(t as u32);
            carry = t >> 32;
        }
        limbs.push(carry as u32);
        Big { limbs }.trim()
    }

    #[cfg(test)]
    /// `self - other` for `self >= other`; saturates at zero otherwise.
    pub(crate) fn sub(&self, other: &Big) -> Big {
        if self.cmp_big(other) != Ordering::Greater {
            return Big::zero();
        }
        let mut limbs = Vec::with_capacity(self.limbs.len());
        let mut borrow: i64 = 0;
        for (i, &limb) in self.limbs.iter().enumerate() {
            let b = i64::from(other.limbs.get(i).copied().unwrap_or(0));
            let mut t = i64::from(limb) - b - borrow;
            borrow = 0;
            if t < 0 {
                t += 1 << 32;
                borrow = 1;
            }
            limbs.push(t as u32);
        }
        Big { limbs }.trim()
    }

    pub(crate) fn shl(&self, bits: u32) -> Big {
        if self.is_zero() {
            return Big::zero();
        }
        let words = (bits / 32) as usize;
        let rest = bits % 32;
        let mut limbs = vec![0u32; words];
        let mut carry: u32 = 0;
        for &limb in &self.limbs {
            if rest == 0 {
                limbs.push(limb);
            } else {
                limbs.push((limb << rest) | carry);
                carry = limb >> (32 - rest);
            }
        }
        limbs.push(carry);
        Big { limbs }.trim()
    }

    pub(crate) fn pow10(k: u32) -> Big {
        let mut v = Big::from_u128(1);
        for _ in 0..k {
            v = v.mul_small(10);
        }
        v
    }

    pub(crate) fn cmp_big(&self, other: &Big) -> Ordering {
        self.limbs
            .len()
            .cmp(&other.limbs.len())
            .then_with(|| self.limbs.iter().rev().cmp(other.limbs.iter().rev()))
    }
}

/// A finite float as `mantissa * 2^exponent` (sign dropped); `None` for infinities and NaN.
pub(crate) fn float_parts(x: f64) -> Option<(u64, i32)> {
    if !x.is_finite() {
        return None;
    }
    let bits = x.to_bits();
    let exp_field = ((bits >> 52) & 0x7ff) as i32;
    let fraction = bits & ((1u64 << 52) - 1);
    Some(if exp_field == 0 {
        (fraction, -1074)
    } else {
        (fraction | (1u64 << 52), exp_field - 1075)
    })
}

/// Compares `magnitude * 10^-scale` with the finite float `|x|`, exactly.
pub(crate) fn cmp_decimal_with_f64(magnitude: u128, scale: u32, x: f64) -> Ordering {
    let Some((m, e)) = float_parts(x) else {
        return Ordering::Less;
    };
    // magnitude / 10^scale  <=>  m * 2^e, multiplied by 10^scale * 2^max(-e, 0) on both sides.
    let lhs = Big::from_u128(magnitude).shl(e.min(0).unsigned_abs());
    let rhs = Big::from_u128(u128::from(m))
        .mul(&Big::pow10(scale))
        .shl(e.max(0).unsigned_abs());
    lhs.cmp_big(&rhs)
}
