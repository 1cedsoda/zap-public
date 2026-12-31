//! Laplace's equation on a cross-section, by finite differences: the oracle the closed-form models are
//! measured against, and the evaluation of cross-sections none of them covers.
//!
//! The potential lives on the nodes of a rectilinear grid whose lines pass through every edge of the section
//! and crowd towards them, where the field is singular; the permittivity is constant per cell (the five-point
//! scheme in flux form, e.g. H. E. Green, "The Numerical Solution of Some Important Transmission-Line
//! Problems", IEEE Trans. MTT-13, 1965, pp. 676-692). The linear system is solved directly, so the result
//! depends on no iteration count. Two grids, the second with every cell split, give the extrapolated value
//! (the scheme is of second order) and the estimate of its error.

mod band;
mod grid;

use zap_base::num::Nm;
use zap_base::num::math::sqrt;

use self::band::Banded;
use self::grid::Grid;
use super::{SiError, VACUUM_IMPEDANCE};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x0: Nm,
    pub y0: Nm,
    pub x1: Nm,
    pub y1: Nm,
}

/// A rectangle of dielectric. Later regions lie over earlier ones, conductors over all; what no region covers
/// is air.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Region {
    pub rect: Rect,
    pub er: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Ground,
    /// The index of a row of the capacitance matrix; rectangles with the same index are one conductor.
    Signal(usize),
}

/// A perfect conductor; a rectangle of zero height or width is an infinitely thin strip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Conductor {
    pub rect: Rect,
    pub role: Role,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wall {
    /// A grounded plane.
    Ground,
    /// No flux through the wall: a plane of symmetry, or open space when the wall is far away.
    Open,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Section {
    pub bounds: Rect,
    pub bottom: Wall,
    pub top: Wall,
    pub sides: Wall,
    pub regions: Vec<Region>,
    pub conductors: Vec<Conductor>,
}

/// Maxwell capacitance matrices per length, in units of the vacuum permittivity.
#[derive(Debug, Clone, PartialEq)]
pub struct Capacitance {
    /// With the dielectrics; `with[i][j]` is the charge on `i` for 1 V on `j` and 0 V on the others.
    pub with: Vec<Vec<f64>>,
    /// With air everywhere.
    pub air: Vec<Vec<f64>>,
    /// Estimated relative error of an impedance derived from these.
    pub error: f64,
}

/// What the walls of the box and rounding add to the error of the grid.
const ERROR_FLOOR: f64 = 0.001;

/// The capacitance matrix of the signals of a section.
///
/// # Errors
/// [`SiError::Section`] for a malformed section.
pub fn capacitance(section: &Section) -> Result<Capacitance, SiError> {
    let signals = check(section)?;
    let coarse = on_grid(section, signals, 1)?;
    let fine = on_grid(section, signals, 2)?;
    let mut error = 0.0_f64;
    let mut extrapolate = |c: &[Vec<f64>], f: &[Vec<f64>]| -> Vec<Vec<f64>> {
        c.iter()
            .zip(f)
            .enumerate()
            .map(|(i, (c, f))| {
                // Errors count against the diagonal: a weak coupling may be small without mattering.
                let scale = f[i];
                c.iter()
                    .zip(f)
                    .map(|(c, f)| {
                        let correction = (f - c) / 3.0;
                        error = error.max(correction.abs() / scale);
                        f + correction
                    })
                    .collect()
            })
            .collect()
    };
    let with = extrapolate(&coarse.0, &fine.0);
    let air = extrapolate(&coarse.1, &fine.1);
    Ok(Capacitance {
        with,
        air,
        error: error + ERROR_FLOOR,
    })
}

/// Impedance in ohm and effective permittivity of a mode from its two capacitances per length.
pub(super) fn mode(with: f64, air: f64) -> (f64, f64) {
    (VACUUM_IMPEDANCE / sqrt(with * air), with / air)
}

/// The number of signals.
fn check(section: &Section) -> Result<usize, SiError> {
    let b = section.bounds;
    if b.x0 >= b.x1 || b.y0 >= b.y1 {
        return Err(SiError::section("empty bounds"));
    }
    let inside = |r: &Rect| r.x0 >= b.x0 && r.x1 <= b.x1 && r.y0 >= b.y0 && r.y1 <= b.y1;
    if !section.regions.iter().all(|r| {
        inside(&r.rect) && r.rect.x0 < r.rect.x1 && r.rect.y0 < r.rect.y1 && r.er.is_finite() && r.er >= 1.0
    }) {
        return Err(SiError::section(
            "region empty, outside the bounds or with er < 1",
        ));
    }
    if !section
        .conductors
        .iter()
        .all(|c| inside(&c.rect) && c.rect.x0 <= c.rect.x1 && c.rect.y0 <= c.rect.y1)
    {
        return Err(SiError::section("conductor outside the bounds"));
    }
    let signal = |c: &Conductor| match c.role {
        Role::Signal(i) => Some(i),
        Role::Ground => None,
    };
    let count = section
        .conductors
        .iter()
        .filter_map(signal)
        .max()
        .map_or(0, |i| i + 1);
    if count == 0 || !(0..count).all(|i| section.conductors.iter().any(|c| signal(c) == Some(i))) {
        return Err(SiError::section("signals are not numbered from 0 without holes"));
    }
    let touch = |a: &Rect, b: &Rect| a.x0 <= b.x1 && b.x0 <= a.x1 && a.y0 <= b.y1 && b.y0 <= a.y1;
    for (i, a) in section.conductors.iter().enumerate() {
        if section.conductors[..i]
            .iter()
            .any(|c| c.role != a.role && touch(&a.rect, &c.rect))
        {
            return Err(SiError::section("conductors touch"));
        }
        let grounded = (section.bottom == Wall::Ground && a.rect.y0 == b.y0)
            || (section.top == Wall::Ground && a.rect.y1 == b.y1)
            || (section.sides == Wall::Ground && (a.rect.x0 == b.x0 || a.rect.x1 == b.x1));
        if grounded && a.role != Role::Ground {
            return Err(SiError::section("a signal touches a grounded wall"));
        }
    }
    let any_ground = [section.bottom, section.top, section.sides].contains(&Wall::Ground)
        || section.conductors.iter().any(|c| c.role == Role::Ground);
    if !any_ground {
        return Err(SiError::section("nothing is grounded"));
    }
    Ok(count)
}

type Matrix = Vec<Vec<f64>>;

/// The matrices with dielectrics and with air on one grid.
fn on_grid(section: &Section, signals: usize, split: usize) -> Result<(Matrix, Matrix), SiError> {
    let grid = Grid::new(section, split).ok_or_else(|| SiError::section("coordinate outside the grid"))?;
    let air = matrix(&grid, signals, &vec![1.0; grid.cells()]);
    // A homogeneous section needs no second solve.
    let first = grid.er.first().copied().unwrap_or(1.0);
    let with = if grid.er.iter().all(|e| e.to_bits() == first.to_bits()) {
        air.iter()
            .map(|r| r.iter().map(|c| c * first).collect())
            .collect()
    } else {
        matrix(&grid, signals, &grid.er)
    };
    Ok((with, air))
}

fn matrix(grid: &Grid, signals: usize, er: &[f64]) -> Matrix {
    let edges = grid.edges(er);
    let n = grid.nodes();
    let mut a = Banded::new(n, grid.inner());
    for &(i, j, g) in &edges {
        match (grid.fixed[i], grid.fixed[j]) {
            (None, None) => a.couple(i, j, g),
            (None, Some(_)) => a.add_diagonal(i, g),
            (Some(_), None) => a.add_diagonal(j, g),
            (Some(_), Some(_)) => {}
        }
    }
    for (i, fixed) in grid.fixed.iter().enumerate() {
        if fixed.is_some() {
            a.add_diagonal(i, 1.0);
        }
    }
    a.factor();
    let potentials: Vec<Vec<f64>> = (0..signals)
        .map(|s| {
            let at = |i: usize| grid.fixed[i].map(|role| if role == Role::Signal(s) { 1.0 } else { 0.0 });
            let mut v: Vec<f64> = (0..n).map(|i| at(i).unwrap_or(0.0)).collect();
            for &(i, j, g) in &edges {
                match (at(i), at(j)) {
                    (None, Some(p)) => v[i] += g * p,
                    (Some(p), None) => v[j] += g * p,
                    _ => {}
                }
            }
            a.solve(&mut v);
            v
        })
        .collect();
    // The mutual energy: symmetric by construction, and its error is the square of that of the potentials.
    potentials
        .iter()
        .map(|p| {
            potentials
                .iter()
                .map(|q| {
                    edges
                        .iter()
                        .map(|&(i, j, g)| g * (p[i] - p[j]) * (q[i] - q[j]))
                        .sum()
                })
                .collect()
        })
        .collect()
}
