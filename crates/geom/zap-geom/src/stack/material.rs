//! Dielectric materials: permittivity and loss over frequency. Integers, so that a stackup is a value that
//! can be compared and hashed.

use zap_base::num::math;

/// Where a number was read, and when.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Source {
    pub url: &'static str,
    /// ISO date.
    pub read: &'static str,
}

/// The values of a material at one frequency.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MaterialPoint {
    pub hz: u64,
    /// Relative permittivity in thousandths.
    pub er_milli: u32,
    /// Loss tangent in millionths; `None` where the source states none.
    pub loss_ppm: Option<u32>,
}

/// A dielectric by name, with its table over frequency.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Material {
    pub name: String,
    points: Vec<MaterialPoint>,
    /// `None`: the values are the designer's, or unverified.
    pub source: Option<Source>,
}

impl Material {
    /// The points in any order; of two at one frequency the first counts.
    pub fn new(name: impl Into<String>, mut points: Vec<MaterialPoint>, source: Option<Source>) -> Material {
        points.sort_by_key(|p| p.hz);
        points.dedup_by_key(|p| p.hz);
        Material {
            name: name.into(),
            points,
            source,
        }
    }

    /// Sorted by frequency.
    pub fn points(&self) -> &[MaterialPoint] {
        &self.points
    }

    /// Relative permittivity at `hz`: linear in the logarithm of the frequency between two points, constant
    /// outside the table. `None` for a material without points.
    pub fn er_at(&self, hz: f64) -> Option<f64> {
        let table: Vec<(u64, f64)> = self
            .points
            .iter()
            .map(|p| (p.hz, f64::from(p.er_milli) / 1e3))
            .collect();
        interpolate(&table, hz)
    }

    /// The loss tangent at `hz`, from the points that state one, like [`Material::er_at`].
    pub fn loss_tangent_at(&self, hz: f64) -> Option<f64> {
        let table: Vec<(u64, f64)> = self
            .points
            .iter()
            .filter_map(|p| Some((p.hz, f64::from(p.loss_ppm?) / 1e6)))
            .collect();
        interpolate(&table, hz)
    }
}

fn interpolate(table: &[(u64, f64)], hz: f64) -> Option<f64> {
    let first = table.first()?;
    let last = table.last()?;
    if hz.is_nan() || hz <= first.0 as f64 {
        return Some(first.1);
    }
    if hz >= last.0 as f64 {
        return Some(last.1);
    }
    let above = table.iter().position(|p| p.0 as f64 > hz)?;
    let (lo, hi) = (table.get(above.checked_sub(1)?)?, table.get(above)?);
    // A table that starts at 0 Hz has no logarithm there; 1 Hz stands for it.
    let log = |f: f64| math::ln(f.max(1.0));
    let (a, b) = (log(lo.0 as f64), log(hi.0 as f64));
    let t = if b > a { (log(hz) - a) / (b - a) } else { 0.0 };
    Some(lo.1 + (hi.1 - lo.1) * t)
}
