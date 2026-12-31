//! A printed meander monopole that follows a path and is sized for a frequency: the guest module behind
//!
//! ```zap
//! extern module MeanderAntenna(
//!   f0: Frequency, path: Curve, width: Length = 0.5mm, pitch: Length = 1.5mm, reach: Length = 8mm,
//!   ambient stackup: Stackup,
//! ) -> [layout] from wasm("lib/antenna.wasm", sha256: "..") {
//!   port feed: Net
//!   out f_est: Frequency
//!   out length: Length
//!   out depth: Length
//! }
//! ```
//!
//! The copper starts at the start of `path`, where the feed is. Runs across the path at `pitch` are made as long as
//! [`resonance`] asks for, at most `reach`; `f_est` is the resonance of what was drawn, so a design can assert it.
//!
//! The frequency is a textbook approximation, not a field solution: expect several percent of error before a
//! measurement or a simulation, and more next to a housing.

mod resonance;
mod shape;

use zap_guest::num::{Bound, Nm, Rational};
use zap_guest::{Curve, Fact, Fragment, Quantity, exports, record, variants};

use resonance::Meander;
use shape::{Spine, stroke};

/// Copper that belongs to nothing else must stay this far from the antenna.
const CLEARANCE: f64 = 1e6;
const METRE: i128 = 1_000_000_000;

variants! {
    #[derive(Clone, Debug, PartialEq)]
    pub enum Finish { Enig, HaslLeadFree, Osp, ImmersionSilver }

    #[derive(Clone, Debug, PartialEq)]
    pub enum StackLayer {
        copper { weight: Quantity },
        prepreg { name: String, thickness: Quantity, er: Quantity },
        core { name: String, thickness: Quantity, er: Quantity },
        build_up { name: String, thickness: Quantity, er: Quantity },
        flex_core { name: String, thickness: Quantity, er: Quantity },
        bondply { name: String, thickness: Quantity, er: Quantity },
        coverlay { thickness: Quantity },
    }

    /// The layers this module emits facts for.
    #[derive(Clone, Debug, PartialEq)]
    pub enum Layer { top, bottom, inner(n: i64) }
}

record! {
    /// `std::layers::Stackup`.
    #[derive(Clone, Debug, PartialEq)]
    pub struct Stackup { layers: Vec<StackLayer>, finish: Finish, flex: bool, build_up: i64 }
}

fn number(name: &str, quantity: &Quantity) -> Result<f64, String> {
    match quantity.value().map(|value| value.to_f64()) {
        Some(value) if value > 0.0 => Ok(value),
        Some(_) => Err(format!("`{name}` must be more than zero")),
        None => Err(format!(
            "`{name}` must be a single value; write `.nominal`, `.min` or `.max`"
        )),
    }
}

/// A length in whole nanometres.
fn length(name: &str, quantity: &Quantity) -> Result<f64, String> {
    number(name, quantity)?;
    let nm = quantity.value().and_then(|metres| Nm::round_metres(&metres));
    nm.map(|(nm, _)| nm.get() as f64)
        .ok_or_else(|| format!("`{name}` is too long"))
}

fn metres(nm: f64) -> Quantity {
    // Far below 2^53, so the rounded float is the whole number.
    let exact = Rational::new(nm.round() as i128, METRE);
    Quantity::point(exact.map_or(Bound::ZERO, Bound::Exact))
}

/// The permittivity of the dielectrics by thickness, and the number of copper layers.
fn dielectric(stackup: &Stackup) -> Result<(f64, i64), String> {
    let (mut thickness, mut weighted, mut copper) = (0.0, 0.0, 0);
    for layer in &stackup.layers {
        match layer {
            StackLayer::copper { .. } => copper += 1,
            StackLayer::prepreg { thickness: t, er, .. }
            | StackLayer::core { thickness: t, er, .. }
            | StackLayer::build_up { thickness: t, er, .. }
            | StackLayer::flex_core { thickness: t, er, .. }
            | StackLayer::bondply { thickness: t, er, .. } => {
                let t = number("thickness", t)?;
                thickness += t;
                weighted += t * number("er", er)?;
            }
            StackLayer::coverlay { .. } => {}
        }
    }
    if copper == 0 || thickness <= 0.0 {
        return Err("the stackup has no copper or no dielectric".to_owned());
    }
    Ok((weighted / thickness, copper))
}

exports! {
    fn MeanderAntenna(
        f0: Quantity,
        path: Curve,
        width: Quantity,
        pitch: Quantity,
        reach: Quantity,
        stackup: Stackup,
    ) -> Fragment {
        let f0 = number("f0", &f0)?;
        let (width, pitch, reach) = (
            length("width", &width)?,
            length("pitch", &pitch)?,
            length("reach", &reach)?,
        );
        if pitch < 2.0 * width {
            return Err("`pitch` must be at least twice `width`".to_owned());
        }
        let (er, copper) = dielectric(&stackup)?;
        let spine = Spine::new(&path)?;
        let turns = ((spine.length() - 2.0 * width) / pitch).floor();
        if turns < 1.0 {
            return Err("`path` is shorter than one `pitch` and twice `width`".to_owned());
        }

        let mut meander = Meander { spine: spine.length(), turns, pitch, width, depth: 0.0 };
        let wave = resonance::wavelength(f0, er);
        // An even number of nanometres: the runs reach half of it to each side.
        meander.depth = 2.0 * (meander.depth_for(wave, reach) / 2.0).round();
        let f_est = resonance::frequency(meander.wavelength(), er);

        let line = spine.meander(&meander);
        let radiator = stroke(&line, width)
            .ok_or("the meander crosses itself: `path` bends too tightly for the depth it needs")?;
        let band = stroke(&spine.extended(CLEARANCE), meander.depth + width + 2.0 * CLEARANCE)
            .ok_or("the area around the antenna crosses itself: `path` bends too tightly")?;

        let below: Vec<Layer> = (1..copper - 1)
            .map(Layer::inner)
            .chain((copper > 1).then_some(Layer::bottom))
            .collect();
        let mut fragment = Fragment::default()
            .out("f_est", &Quantity::point(f_est.round() as i64))
            .out("length", &metres(shape::length(&line)))
            .out("depth", &metres(meander.depth))
            .fact(
                Fact::new("Copper")
                    .named("radiator")
                    .field("net", "feed")
                    .field("layer", &Layer::top)
                    .field("shape", &radiator),
            );
        if !below.is_empty() {
            fragment = fragment.fact(
                Fact::new("Keepout")
                    .named("clear")
                    .field("area", &band)
                    .field("on", &below)
                    .field("of", "copper"),
            );
        }
        Ok(fragment)
    }
}

#[cfg(test)]
mod tests;
