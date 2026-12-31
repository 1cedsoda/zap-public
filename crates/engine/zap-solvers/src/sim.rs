//! The simulation port ([`Simulator`]): a circuit, one analysis and the quantities asked for in, traces out.
//!
//! The data is the contract between processes (docs 11, "Out-of-process engines"): [`Request`] and
//! [`Response`] are plain JSON with a [`SCHEMA`] version, the same for an engine behind a pipe, the editor
//! server's HTTP API and the result cache. Names are design names (`ldo.c_in`, `rail 3V3`); an adapter
//! translates them to what its engine accepts and back.
//!
//! Results of an engine are not bit-reproducible across versions and platforms. They are cached by
//! [`key`] (engine, adapter and request), never pinned in the lock, compared with tolerances
//! ([`conformance`]) and no part of `tools/wasm_determinism.sh`.

pub mod conformance;
mod error;
mod recorded;
mod validate;

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use zap_base::world::ContentHash;

pub use error::{SimError, SimErrorKind};
pub use recorded::{Recorded, Recording};
pub use validate::MAX_POINTS;
pub use zap_base::engine::EngineId;

/// The version of [`Request`] and [`Response`]; readers refuse others.
pub const SCHEMA: u32 = 1;

/// The simulation port. An implementation answers any valid request or says why not; it never returns a
/// partial result.
pub trait Simulator: Send + Sync {
    /// Name and version of the engine; fails with `sim.engine_missing` where there is none.
    fn engine(&self) -> Result<EngineId, SimError>;

    /// Runs the request, for at most `timeout` of wall-clock time (`sim.timeout`). The traces are those of
    /// [`Request::probes`], in their order.
    fn simulate(&self, request: &Request, timeout: Duration) -> Result<Response, SimError>;
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub schema: u32,
    pub circuit: Circuit,
    pub analysis: Analysis,
    pub probes: Vec<Probe>,
    #[serde(default)]
    pub options: Options,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Circuit {
    /// The node every voltage is measured against.
    pub ground: String,
    pub elements: Vec<Element>,
    /// SPICE model text (`.model`, `.subckt`) the elements refer to: the contents of model files, never
    /// their paths. An engine takes in definitions only and refuses commands and file access
    /// (`sim.model_refused`).
    #[serde(default)]
    pub models: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Element {
    /// Unique in the circuit.
    pub name: String,
    /// The nodes at the terminals, in the order [`Kind`] states.
    pub nodes: Vec<String>,
    pub kind: Kind,
}

/// What an element is. Two-terminal elements have the nodes `[plus, minus]`; values are in SI units.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Kind {
    Resistor {
        ohms: f64,
    },
    Capacitor {
        farads: f64,
    },
    Inductor {
        henries: f64,
    },
    /// An ideal voltage from `plus` to `minus`.
    VoltageSource {
        wave: Wave,
        /// The magnitude in an [`Analysis::Ac`].
        #[serde(default)]
        ac: f64,
    },
    /// An ideal current from `plus` through the source to `minus`.
    CurrentSource {
        wave: Wave,
        #[serde(default)]
        ac: f64,
    },
    /// The voltage `gain * v(control)`; nodes `[plus, minus, control plus, control minus]`.
    VoltageGain {
        gain: f64,
    },
    /// The current `siemens * v(control)` from `plus` through the element to `minus`; nodes as
    /// [`Kind::VoltageGain`].
    Transconductance {
        siemens: f64,
    },
    /// A device or subcircuit defined in [`Circuit::models`], with the nodes in the order of SPICE (diode:
    /// anode, cathode; bipolar: collector, base, emitter; MOSFET: drain, gate, source, bulk) or of its
    /// `.subckt` line.
    Model {
        model: String,
        #[serde(default)]
        params: BTreeMap<String, f64>,
    },
}

/// The value of an independent source over time. Outside a transient analysis the value at time 0 counts.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Wave {
    Dc {
        value: f64,
    },
    /// `from` until `delay`, then to `to` within `rise`; back after `width` within `fall`, every `period`.
    Pulse {
        from: f64,
        to: f64,
        delay: f64,
        rise: f64,
        fall: f64,
        width: f64,
        period: f64,
    },
    /// Straight lines through `(time, value)`, times rising; constant outside them.
    Linear {
        points: Vec<(f64, f64)>,
    },
    Sine {
        offset: f64,
        amplitude: f64,
        hertz: f64,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Analysis {
    /// The DC solution. No axis, one value per trace.
    OperatingPoint,
    /// The DC solution for each value of an independent source, `from` to `to` in steps of `step`.
    DcSweep {
        source: String,
        from: f64,
        to: f64,
        step: f64,
    },
    /// The small-signal response around the operating point, with logarithmic spacing; complex traces.
    Ac {
        from_hertz: f64,
        to_hertz: f64,
        points_per_decade: u32,
    },
    /// Over time from the operating point at time 0. The engine chooses the time points, at most `max_step`
    /// seconds apart.
    Transient { stop: f64, max_step: f64 },
}

/// A quantity to return.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Probe {
    /// The voltage of a node against ground.
    Voltage { node: String },
    /// The current into the first terminal of an element (the `plus` of a two-terminal one; a source that
    /// delivers power has a negative one).
    Current { element: String },
}

impl Probe {
    pub fn voltage(node: impl Into<String>) -> Probe {
        Probe::Voltage { node: node.into() }
    }

    pub fn current(element: impl Into<String>) -> Probe {
        Probe::Current {
            element: element.into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Options {
    pub temperature_celsius: f64,
    /// The relative error the engine may leave in a step.
    pub relative_tolerance: f64,
    /// For models that draw random numbers.
    pub seed: u32,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            temperature_celsius: 27.0,
            relative_tolerance: 1e-3,
            seed: 1,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Response {
    pub schema: u32,
    pub engine: EngineId,
    /// What the values of the traces are over; `None` for an operating point.
    pub axis: Option<Axis>,
    pub traces: Vec<Trace>,
    /// The engine's warnings, in design names.
    #[serde(default)]
    pub notes: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Axis {
    pub quantity: Quantity,
    /// In the order of the analysis; never falling for time and frequency.
    pub values: Vec<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Quantity {
    /// Seconds.
    Time,
    /// Hertz.
    Frequency,
    /// The value of the swept source.
    Sweep,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Trace {
    pub probe: Probe,
    /// One value per axis value.
    pub real: Vec<f64>,
    /// The imaginary parts; empty for a real trace.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub imaginary: Vec<f64>,
}

impl Request {
    pub fn new(circuit: Circuit, analysis: Analysis, probes: Vec<Probe>) -> Request {
        Request {
            schema: SCHEMA,
            circuit,
            analysis,
            probes,
            options: Options::default(),
        }
    }

    /// Reads the JSON form; another [`SCHEMA`] is `sim.schema`, whatever else differs then.
    pub fn from_json(value: serde_json::Value) -> Result<Request, SimError> {
        check_schema(&value)?;
        serde_json::from_value(value).map_err(|e| SimError::invalid(e.to_string()))
    }
}

impl Response {
    /// Reads the JSON form; another [`SCHEMA`] is `sim.schema`.
    pub fn from_json(value: serde_json::Value) -> Result<Response, SimError> {
        check_schema(&value)?;
        serde_json::from_value(value).map_err(|e| SimError::bad_output(e.to_string()))
    }

    pub fn trace(&self, probe: &Probe) -> Option<&Trace> {
        self.traces.iter().find(|t| t.probe == *probe)
    }

    /// The (real, imaginary) value of a trace at `x` on the axis, on a straight line between neighbours;
    /// `None` outside the axis or without the trace. An operating point has the same value everywhere.
    pub fn value_at(&self, probe: &Probe, x: f64) -> Option<(f64, f64)> {
        let trace = self.trace(probe)?;
        let at = |i: usize| {
            let imaginary = trace.imaginary.get(i).copied().unwrap_or(0.0);
            trace.real.get(i).map(|real| (*real, imaginary))
        };
        let Some(axis) = &self.axis else {
            return at(0);
        };
        if axis.values.len() == 1 {
            return at(0);
        }
        // A sweep may run downwards, so neighbours enclose `x` in either order.
        let i = axis
            .values
            .windows(2)
            .position(|w| (w[0] <= x && x <= w[1]) || (w[1] <= x && x <= w[0]))?;
        let (from, to) = (axis.values[i], axis.values[i + 1]);
        let span = to - from;
        let part = if span.abs() > 0.0 { (x - from) / span } else { 0.0 };
        let (a, b) = (at(i)?, at(i + 1)?);
        Some((a.0 + (b.0 - a.0) * part, a.1 + (b.1 - a.1) * part))
    }
}

fn check_schema(value: &serde_json::Value) -> Result<(), SimError> {
    match value.get("schema").and_then(serde_json::Value::as_u64) {
        Some(found) if found == u64::from(SCHEMA) => Ok(()),
        Some(found) => Err(SimError::schema(found)),
        None => Err(SimError::invalid("the message has no `schema`".to_owned())),
    }
}

/// The cache key of a result: the hash of the contract version, the engine and the whole request.
pub fn key(engine: &EngineId, request: &Request) -> Result<ContentHash, SimError> {
    hash(&(SCHEMA, engine, request))
}

fn hash(value: &impl Serialize) -> Result<ContentHash, SimError> {
    let json = serde_json::to_vec(value).map_err(|e| SimError::encode(e))?;
    Ok(ContentHash::of(&json))
}
