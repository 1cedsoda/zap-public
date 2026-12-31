//! The CAD kernel port ([`CadKernel`]): the bytes of a STEP file in, a [`Model`] out, a tessellated mesh with
//! names and colors and the planar faces that alignment needs ([`align`]). [`PlacedModel`] puts one into a
//! footprint's body ([`crate::footprint::Body3d::models`]).
//!
//! The data is the contract between processes (docs 11, "Out-of-process engines"). A request on an engine's
//! standard input is one line of JSON and the file ([`request`]), the answer is a [`Model`] as JSON. Lengths are
//! integer nanometers whatever unit the file uses.
//!
//! A tessellation is not bit-reproducible across kernel versions. It is cached by [`key`] (contract, engine,
//! tolerance and the file's hash), never pinned, and compared with tolerances ([`conformance`]).

pub mod align;
pub mod conformance;
mod error;
mod placed;
mod recorded;

#[cfg(test)]
mod tests;

use std::time::Duration;

use serde::{Deserialize, Serialize};
use zap_base::num::{Angle, Nm};
use zap_base::world::ContentHash;

pub use error::{CadError, CadErrorKind};
pub use placed::{PlacedModel, Pose};
pub use recorded::{Recorded, Recording};
pub use zap_base::engine::EngineId;

/// The version of the request and of [`Model`]; readers refuse others.
pub const SCHEMA: u32 = 1;

/// No coordinate of a model is farther from the origin (10 km), so sums and products of a few fit their types.
pub const MAX_COORDINATE: Nm = Nm(10_000_000_000_000);

/// The kernel port. An implementation answers for any STEP file with a shape in it or says why not.
pub trait CadKernel: Send + Sync {
    /// Name and version of the engine; fails with `cad.engine_missing` where there is none.
    fn engine(&self) -> Result<EngineId, CadError>;

    /// Reads a STEP file and tessellates it, in at most `timeout` of wall-clock time (`cad.timeout`).
    fn import(&self, step: &[u8], tessellation: &Tessellation, timeout: Duration) -> Result<Model, CadError>;
}

/// How close the triangles follow curved faces. Planar faces are exact.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tessellation {
    /// The largest distance between a face and its triangles.
    pub chord: Nm,
    /// The largest angle between neighbouring triangles of a curved face.
    pub angle: Angle,
}

impl Default for Tessellation {
    /// 50 µm and 20°: a pin of 1 mm is round on screen and a connector stays below some ten thousand triangles.
    fn default() -> Tessellation {
        Tessellation {
            chord: Nm(50_000),
            angle: Angle(20_000_000),
        }
    }
}

/// An imported file: every solid and surface in the file's own coordinates, assemblies resolved.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Model {
    pub schema: u32,
    pub engine: EngineId,
    /// The length units the file states, for the reader; the coordinates are nanometers already.
    #[serde(default)]
    pub units: Vec<String>,
    pub parts: Vec<ModelPart>,
    pub planes: Vec<PlanarFace>,
    /// The engine's warnings.
    #[serde(default)]
    pub notes: Vec<String>,
}

/// The faces of one color of one solid.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelPart {
    /// The product or solid name in the file; may be empty.
    pub name: String,
    /// sRGB with alpha; `None` where the file states none.
    pub color: Option<[u8; 4]>,
    pub positions: Vec<[Nm; 3]>,
    /// Three per triangle, counterclockwise seen from outside.
    pub indices: Vec<u32>,
}

/// A planar face of a part.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlanarFace {
    /// The index in [`Model::parts`].
    pub part: u32,
    /// The outward unit normal in billionths.
    pub normal: [i64; 3],
    /// In square micrometers.
    pub area: i64,
    /// The face's box.
    pub min: [Nm; 3],
    pub max: [Nm; 3],
}

impl Model {
    /// Reads the JSON form; another [`SCHEMA`] is `cad.schema`, a model that contradicts itself (an index
    /// without a vertex) `cad.bad_output`.
    pub fn from_json(bytes: &[u8]) -> Result<Model, CadError> {
        /// The version alone, so another one is told apart from a damaged message.
        #[derive(Deserialize)]
        struct Version {
            schema: u32,
        }
        let bad = |e: serde_json::Error| CadError::bad_output(e.to_string());
        let version: Version = serde_json::from_slice(bytes).map_err(bad)?;
        if version.schema != SCHEMA {
            return Err(CadError::schema(version.schema));
        }
        let model: Model = serde_json::from_slice(bytes).map_err(bad)?;
        model.check()?;
        Ok(model)
    }

    fn check(&self) -> Result<(), CadError> {
        let bad = |what: String| Err(CadError::bad_output(what));
        let near = |p: &[Nm; 3]| {
            p.iter()
                .all(|v| (-MAX_COORDINATE.0..=MAX_COORDINATE.0).contains(&v.0))
        };
        for (i, part) in self.parts.iter().enumerate() {
            if !part.indices.len().is_multiple_of(3) {
                return bad(format!("part {i} ends within a triangle"));
            }
            if part.indices.iter().any(|k| *k as usize >= part.positions.len()) {
                return bad(format!("a triangle of part {i} names a vertex that is not there"));
            }
            if !part.positions.iter().all(near) {
                return bad(format!("part {i} is more than 10 km away"));
            }
        }
        for (i, face) in self.planes.iter().enumerate() {
            if face.part as usize >= self.parts.len() {
                return bad(format!("planar face {i} belongs to no part"));
            }
            if !near(&face.min) || !near(&face.max) || face.area < 0 {
                return bad(format!("planar face {i} is out of range"));
            }
        }
        if self.triangles() == 0 {
            return bad("the model has no triangle".to_owned());
        }
        Ok(())
    }

    pub fn triangles(&self) -> usize {
        self.parts.iter().map(|p| p.indices.len() / 3).sum()
    }

    /// The box around every vertex, as `(min, max)`; `None` without one.
    pub fn bounds(&self) -> Option<([Nm; 3], [Nm; 3])> {
        bounds(self.vertices())
    }

    pub(crate) fn vertices(&self) -> impl Iterator<Item = [Nm; 3]> + '_ {
        self.parts.iter().flat_map(|p| p.positions.iter().copied())
    }
}

/// The smallest box around `points`, as `(min, max)`.
pub(crate) fn bounds(points: impl Iterator<Item = [Nm; 3]>) -> Option<([Nm; 3], [Nm; 3])> {
    points.map(|p| (p, p)).reduce(|(lo, hi), (p, q)| {
        (
            core::array::from_fn(|k| lo[k].min(p[k])),
            core::array::from_fn(|k| hi[k].max(q[k])),
        )
    })
}

/// Checks what every engine refuses before it starts: a file that is no STEP file and a useless tolerance.
pub fn check_request(step: &[u8], tessellation: &Tessellation) -> Result<(), CadError> {
    let invalid = |what: &str| Err(CadError::invalid(what.to_owned()));
    let text = step
        .strip_prefix(b"\xef\xbb\xbf")
        .unwrap_or(step)
        .trim_ascii_start();
    if !text.starts_with(b"ISO-10303-21") {
        return invalid(if step.starts_with(b"PK") {
            "it is a zip archive; unpack the STEP file first"
        } else {
            "it is no STEP file (it does not begin with `ISO-10303-21`)"
        });
    }
    if tessellation.chord.0 < 100 || tessellation.chord > MAX_COORDINATE {
        return invalid("the chord tolerance is not at least 100 nm");
    }
    if !(1_000_000..=90_000_000).contains(&tessellation.angle.0) {
        return invalid("the angle tolerance is not between 1 and 90 degrees");
    }
    Ok(())
}

/// The request as an engine reads it: a line of JSON with the length of the file, then the file.
pub fn request(step: &[u8], tessellation: &Tessellation) -> Result<Vec<u8>, CadError> {
    #[derive(Serialize)]
    struct Head {
        schema: u32,
        chord: Nm,
        angle: Angle,
        bytes: usize,
    }
    check_request(step, tessellation)?;
    let mut message = serde_json::to_vec(&Head {
        schema: SCHEMA,
        chord: tessellation.chord,
        angle: tessellation.angle,
        bytes: step.len(),
    })
    .map_err(|e| CadError::encode(e))?;
    message.push(b'\n');
    message.extend_from_slice(step);
    Ok(message)
}

/// The cache key of a model: the contract version, the engine, the tolerances and the hash of the file.
pub fn key(engine: &EngineId, step: &[u8], tessellation: &Tessellation) -> Result<ContentHash, CadError> {
    let file = ContentHash::of(step).to_string();
    let json = serde_json::to_vec(&(SCHEMA, engine, tessellation, file)).map_err(|e| CadError::encode(e))?;
    Ok(ContentHash::of(&json))
}
