//! Lines on the layers of a board: [`si`] behind the port the signal rules read through ([`LineModel`]), and the
//! dimensions a route takes from an impedance profile ([`shape`]).
//!
//! A field solution takes up to a second or two, and the same few cross-sections are asked for on every build, so
//! results are kept by what went into them. They are pure functions of it: the memory changes how fast an answer
//! comes, never which.

use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};

use zap_base::num::Nm;
use zap_geom::board::signal::{CrossSection, LineModel, LineValues, Spread};
use zap_geom::layers::LayerKind;
use zap_geom::stack::LayerStack;

use super::si::{self, Above, Band, Layer, Line, Method, Quantity, Target, Trace, Unknown};

/// Where the permittivity of the laminates is taken.
const FREQUENCY: f64 = 1e9;
/// What the search for a width looks between.
const WIDTHS: (Nm, Nm) = (Nm(50_000), Nm(5_000_000));
/// Widths are whole micrometres.
const STEP: i64 = 1_000;
/// How many results are kept. A board has a few dozen cross-sections.
const KEPT: usize = 4_096;

type Memory<T> = Mutex<BTreeMap<Vec<i64>, T>>;

/// The answer to `key` from `memory`, else that of `find`. The lock is not held while it computes.
fn remember<T: Clone>(memory: &Memory<T>, key: Vec<i64>, find: impl FnOnce() -> T) -> T {
    let locked = || memory.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(known) = locked().get(&key) {
        return known.clone();
    }
    let found = find();
    let mut memory = locked();
    if memory.len() >= KEPT {
        memory.clear();
    }
    memory.insert(key, found.clone());
    found
}

/// Everything a line is, as numbers.
fn key(line: &Line) -> Vec<i64> {
    let bits = |v: f64| i64::from_ne_bytes(v.to_bits().to_ne_bytes());
    let gap = |g: Option<Nm>| g.map_or(-1, |g| g.0);
    let mut out = vec![
        line.width.0,
        line.thickness.0,
        gap(line.pair_gap),
        gap(line.coplanar_gap),
        line.below.height.0,
        bits(line.below.er),
    ];
    match line.above {
        Above::Open(None) => out.push(0),
        Above::Open(Some(c)) => out.extend([1, c.on_base.0, c.on_trace.0, bits(c.er)]),
        Above::Plane(d) => out.extend([2, d.height.0, bits(d.er)]),
    }
    out
}

/// The layers of a stackup as a field sees them, each with its index in the stackup; or the material nobody knows.
fn sheets(stack: &LayerStack) -> Result<(Vec<Layer>, Vec<usize>), String> {
    let mut out = Vec::new();
    let mut index = Vec::new();
    for (i, layer) in stack.stackup().layers().iter().enumerate() {
        let er = || {
            let sheet = stack.sheet(i).and_then(|s| s.material.er_at(FREQUENCY));
            sheet.ok_or_else(|| layer.material.clone())
        };
        out.push(match layer.kind {
            LayerKind::Copper => Layer::Copper {
                thickness: layer.thickness,
            },
            LayerKind::Dielectric => Layer::Dielectric(si::Dielectric {
                height: layer.thickness,
                er: er()?,
            }),
            LayerKind::Mask => Layer::Coat {
                on_base: layer.thickness,
                on_trace: layer.thickness,
                er: er()?,
            },
            LayerKind::Silk | LayerKind::Paste => continue,
        });
        index.push(i);
    }
    Ok((out, index))
}

/// The line of a cross-section, or why there is none.
fn line(stack: &LayerStack, section: &CrossSection) -> Result<Line, String> {
    let (sheets, index) =
        sheets(stack).map_err(|material| format!("the permittivity of `{material}` is not known"))?;
    let position = |layer: usize| index.iter().position(|i| *i == layer);
    let signal = position(section.signal).ok_or("the stackup has no such layer")?;
    // A layer with a plane of its own refers to the planes beside it.
    let around = section.planes.iter().filter(|p| **p != section.signal);
    let planes: Vec<usize> = around.filter_map(|p| position(*p)).collect();
    let trace = Trace {
        width: section.width,
        pair_gap: section.gap,
        coplanar_gap: None,
    };
    si::line_on(&sheets, signal, &planes, trace).map_err(|why| why.to_string())
}

/// The engine of [`si`] as the signal rules ask it.
#[derive(Clone, Copy, Debug, Default)]
pub struct FieldLines;

impl LineModel for FieldLines {
    fn values(&self, stack: &LayerStack, section: &CrossSection) -> Option<LineValues> {
        static KNOWN: Memory<Option<LineValues>> = Mutex::new(BTreeMap::new());
        let line = line(stack, section).ok()?;
        remember(&KNOWN, key(&line), || {
            let found = si::impedance(&line, Method::Auto).ok()?;
            let impedance = found.single().or_else(|| found.differential())?;
            Some(LineValues {
                impedance: spread(impedance),
                delay: spread(found.signal_mode().delay_per_metre),
            })
        })
    }
}

fn spread(band: Band) -> Spread {
    Spread {
        nominal: band.nominal,
        low: band.range.lo(),
        high: band.range.hi(),
    }
}

/// The copper of a line: the width of a trace, for a pair with the gap between the two.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LineShape {
    pub width: Nm,
    pub gap: Option<Nm>,
}

/// The width that gives `section` an impedance of `ohms`, a differential one where it has a gap; its own width does not
/// count.
///
/// # Errors
/// Why there is none, in words.
pub fn shape(stack: &LayerStack, section: &CrossSection, ohms: f64) -> Result<LineShape, String> {
    static KNOWN: Memory<Result<Nm, String>> = Mutex::new(BTreeMap::new());
    let line = line(
        stack,
        &CrossSection {
            width: WIDTHS.0,
            ..section.clone()
        },
    )?;
    let mut asked = key(&line);
    asked.push(i64::from_ne_bytes(ohms.to_bits().to_ne_bytes()));
    let target = Target {
        quantity: match section.gap {
            Some(_) => Quantity::Differential,
            None => Quantity::Single,
        },
        ohms,
    };
    let width = remember(&KNOWN, asked, || {
        si::solve(&line, Unknown::Width, target, WIDTHS, Method::Auto)
            .map(|found| Nm((found.value.0 + STEP / 2) / STEP * STEP))
            .map_err(|why| why.to_string())
    })?;
    Ok(LineShape {
        width,
        gap: section.gap,
    })
}

#[cfg(test)]
mod tests;
