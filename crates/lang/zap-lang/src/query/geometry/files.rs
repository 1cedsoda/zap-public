//! Calls that name a file: `import_shape`, `import_raster`, `import_placement` and `step`.

use std::sync::Arc;

use zap_base::diag::Severity;
use zap_base::num::Angle;
use zap_base::world::{Bytes, RootedPath};
use zap_geom::cad::Pose;
use zap_geom::drawing::{DrawingError, DrawingErrorKind, Pick, Size, Trace, TraceMode};
use zap_geom::value::{GeomError, ModelFile};

use super::super::super::program::{FileIx, Space};
use super::super::codes;
use super::super::eval::Eval;
use super::super::fragment::Finding;
use super::super::outside::FileRead;
use super::super::value::{KernelCall, Struct, Value};
use super::{Args, DefId, Geometry, Given, Places, Solid, Stop, World};
use super::{coordinate, degrees, geometry, known, metres, optional, point, single, unexpected};

const PLACEMENT: &str = "import_placement";
const RASTER: &str = "import_raster";
/// The parameter that names the file.
const PATH: &str = "path";
/// The file that writes the call, as a hidden argument of a call that waits: paths are relative to it.
const FROM: &str = "from";

pub(super) fn is_file_call(w: &World<'_>, def: DefId) -> bool {
    let name = w.name(def);
    let file = match name {
        "import_shape" | RASTER | "step" => "geometry",
        PLACEMENT => "layout",
        _ => return false,
    };
    w.is_std(def, file, name)
}

/// What a file holds, and what is to be said about it.
struct Loaded {
    value: Value,
    notes: Arc<[String]>,
}

/// The value of a call in the file `from`.
fn load(w: &World<'_>, name: &str, from: FileIx, args: &Args) -> Result<Loaded, Stop> {
    let given = Given(args);
    let missing = |message: String| Stop::fault(codes::IMPORT_MISSING, message).at(PATH);
    let (path, bytes) = match w.read_file(from, &given.read(PATH, text)?) {
        FileRead::Found { path, bytes } => (path, bytes),
        FileRead::Missing { path } => return Err(missing(format!("there is no file `{}`", path.path))),
        FileRead::Invalid { message } => return Err(missing(message)),
        FileRead::Unknown => return Err(Stop::Later),
    };
    if name == "step" {
        let value = model(path, &bytes);
        return Ok(Loaded {
            value,
            notes: [].into(),
        });
    }
    if name == PLACEMENT {
        let value = placement(w, &path, &bytes, &given.read("name", text)?)?;
        return Ok(Loaded {
            value,
            notes: [].into(),
        });
    }
    if name == RASTER {
        let shape = w.traced(&bytes, &tracing(w, &given)?).ok_or(Stop::Later)??;
        return Ok(Loaded {
            value: Value::Geometry(shape.geometry),
            notes: shape.notes,
        });
    }
    let (layer, block) = (
        given.read("layer", maybe(text))?,
        given.read("block", maybe(text))?,
    );
    let size = match (given.read("unit", maybe(unit))?, given.read("fit", maybe(point))?) {
        (None, None) => Size::Own,
        (Some(unit), None) => Size::Unit(unit),
        (None, Some(of)) => Size::Fit(of.x, of.y),
        (Some(_), Some(_)) => {
            let message = "a drawing has the size of its unit or that of a box, one of the two";
            return Err(Stop::invalid(message).at("fit"));
        }
    };
    let pick = Pick {
        layer: layer.as_deref(),
        block: block.as_deref(),
        size,
    };
    let shape = w.drawing(&bytes, pick).ok_or(Stop::Later)??;
    Ok(Loaded {
        value: Value::Geometry(shape.geometry),
        notes: shape.notes,
    })
}

/// How `import_raster` traces its picture.
fn tracing(w: &World<'_>, given: &Given<'_>) -> Result<Trace, Stop> {
    let length = |v: &Value| coordinate(&single(v)?);
    let mode = given.read("trace", |value| {
        let Value::Variant { def, index, data } = value else {
            return Err(unexpected(value));
        };
        match w.variant(*def, *index) {
            Some("outline") => Ok(TraceMode::Outline),
            Some("centerline") => Ok(TraceMode::Centerline),
            Some("halftone") => {
                let of = |name: &str| {
                    let found = data.iter().find(|(n, _)| n.as_deref() == Some(name));
                    found.map(|(_, v)| v.plain()).ok_or(Stop::Broken)
                };
                let turn = Angle::round_degrees(&single(of("angle")?)?);
                Ok(TraceMode::Halftone {
                    pitch: length(of("pitch")?)?,
                    smallest: length(of("smallest")?)?,
                    angle: turn.ok_or_else(GeomError::out_of_range)?.0,
                })
            }
            _ => Err(Stop::Broken),
        }
    })?;
    Ok(Trace {
        width: given.length("width")?,
        mode,
        threshold: given.number("threshold")?.to_f64(),
        invert: given.read("invert", |v| match v {
            Value::Bool(yes) => Ok(*yes),
            v => Err(unexpected(v)),
        })?,
        tolerance: given.read("tolerance", maybe(length))?,
        // Square metres.
        min_area: given.number("min_area")?.to_f64() * 1e18,
    })
}

/// The shape in a STEP file. Its geometry stays in the file: the CAD kernel reads it once the design is known.
fn model(path: RootedPath, bytes: &Bytes) -> Value {
    let file = ModelFile {
        path,
        content: bytes.hash(),
    };
    let pose = Pose::default();
    geometry(Geometry::Solid(Solid::Model { file, pose }))
}

/// Where a board of mechanical design has the part `name`.
fn placement(w: &World<'_>, path: &RootedPath, bytes: &Bytes, name: &str) -> Result<Value, Stop> {
    let station = w.place(bytes, name).ok_or(Stop::Later)??;
    let station = station.ok_or_else(|| {
        let message = format!("`{}` has no part `{name}`", path.path);
        Stop::fault(codes::IMPORT_MISSING, message).at("name")
    })?;
    let side = if station.side.is_bottom() { "bottom" } else { "top" };
    let def = |module: &str, name: &str| w.program.std_def(module, Space::Value, name);
    let enumeration = def("layers", "Side").ok_or(Stop::Broken)?;
    let of = def("layout", "ImportedPlace").ok_or(Stop::Broken)?;
    let index = w
        .signatures
        .enums
        .get(&enumeration)
        .and_then(|(_, variants)| variants.iter().position(|v| v.name == side))
        .and_then(|i| u32::try_from(i).ok());
    let side = Value::Variant {
        def: enumeration,
        index: index.ok_or(Stop::Broken)?,
        data: Vec::new().into(),
    };
    let at = Value::Tuple([metres(station.at.x), metres(station.at.y)].into());
    let fields = vec![
        ("at".into(), at),
        ("rot".into(), degrees(station.rot.normalized())),
        ("side".into(), side),
    ];
    Ok(Value::Struct(Arc::new(Struct {
        def: of,
        fields,
        site: None,
        call: None,
    })))
}

fn text(value: &Value) -> Result<Arc<str>, Stop> {
    match value.plain() {
        Value::Str(text) => Ok(Arc::clone(text)),
        v => Err(unexpected(v)),
    }
}

/// The nanometres of one unit, which need not be whole: a thousandth of an inch, a pixel.
fn unit(value: &Value) -> Result<f64, Stop> {
    let nm = single(value)?.to_f64() * 1e9;
    if nm > 0.0 && nm.is_finite() {
        Ok(nm)
    } else {
        Err(GeomError::not_positive().into())
    }
}

fn maybe<T>(of: impl Fn(&Value) -> Result<T, Stop>) -> impl Fn(&Value) -> Result<Option<T>, Stop> {
    move |value| optional(value).map(&of).transpose()
}

impl From<DrawingError> for Stop {
    fn from(error: DrawingError) -> Stop {
        let (code, argument) = match error.kind() {
            DrawingErrorKind::NoLayer { .. } => (codes::IMPORT_MISSING, Some("layer")),
            DrawingErrorKind::NoBlock { .. } => (codes::IMPORT_MISSING, Some("block")),
            DrawingErrorKind::Unreadable { .. } | DrawingErrorKind::TooLarge { .. } => {
                (codes::IMPORT_UNREADABLE, Some(PATH))
            }
            _ => (codes::GEOM_INVALID, None),
        };
        let stop = Stop::fault(code, error.message());
        argument.map_or(stop.clone(), |name| stop.at(name))
    }
}

/// A call that waited, now that its arguments are known. What a drawing lacks is only said about calls that did not
/// wait.
pub(super) fn waited(w: &World<'_>, name: &str, args: &Args) -> Result<Value, Stop> {
    let from = Given(args).read(FROM, |v| match v {
        Value::Int(file) => u32::try_from(*file).map_err(|_| Stop::Later),
        _ => Err(Stop::Later),
    })?;
    load(w, name, FileIx(from), args).map(|loaded| loaded.value)
}

pub(super) fn call(
    eval: &mut Eval<'_, '_>,
    def: DefId,
    mut args: Vec<(Arc<str>, Value)>,
    at: &Places,
) -> Value {
    let name = eval.w.name(def);
    let ready = known(&args);
    if let Ok(path) = Given(&ready).read(PATH, text) {
        // What waits for other arguments depends on the file already.
        eval.read_file(&path);
    }
    match load(eval.w, name, eval.file(), &ready) {
        Ok(loaded) => {
            for note in &*loaded.notes {
                let loc = eval.w.loc(eval.file(), at.call);
                let finding = Finding::error(codes::IMPORT_INCOMPLETE, loc, note.clone());
                eval.out.findings.push(finding.with_severity(Severity::Warning));
            }
            loaded.value
        }
        Err(Stop::Later) => {
            args.push((FROM.into(), Value::Int(i64::from(eval.file().0))));
            Value::Kernel(Arc::new(KernelCall {
                def: Some(def),
                name: name.into(),
                args,
            }))
        }
        Err(Stop::Broken) => Value::Error,
        Err(Stop::Fault(fault)) => super::report(eval, fault, &args, at),
    }
}
