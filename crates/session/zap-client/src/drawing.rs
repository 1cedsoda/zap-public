//! A DXF or SVG file of the project, or a picture that is traced, as a statement of the design (`design.import_drawing`):
//! the board's outline, a shape on the silkscreen or on copper, or a line of a symbol. The dialog and the command both
//! end here.

use serde_json::Value;
use zap_protocol::command::text;
use zap_protocol::drawing::{TRACES, is_picture};
use zap_protocol::op::Operation;
use zap_protocol::registry::Args;
use zap_protocol::{FileData, Query, Request, RequestId};

use crate::command::{CommandError, Nothing};
use crate::edit::imported;
use crate::{Client, Connection, ConnectionError};

/// Where files of other programs go in a project.
pub const FOLDER: &str = "assets";

/// The width of a line where the command states none.
const LINE: &str = "0.15mm";

/// A halftone where the command states none: what most fabs print, with a little room.
pub const PITCH: &str = "0.5mm";
pub const SMALLEST: &str = "0.16mm";

/// The arguments that only drawings have, and those that only pictures have.
const OF_DRAWINGS: [&str; 4] = ["layer", "block", "unit", "fit"];
const OF_PICTURES: [&str; 9] = [
    "picture_width",
    "trace",
    "threshold",
    "invert",
    "tolerance",
    "min_area",
    "pitch",
    "smallest",
    "angle",
];

/// What is wrong with the arguments of `design.import_drawing`. A type and not a text: the editor says it in its
/// language.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Wrong {
    NotLength(String),
    NotSize(String),
    NotPosition(String),
    /// A name with a line break.
    ManyLines,
    /// Both `unit` and `fit`.
    TwoSizes,
    NotSide(String),
    /// What a drawing becomes here has no other side.
    NoSide(String),
    NetOffCopper,
    NetOfLines,
    NotDrawn(String),
    NotTarget(String),
    NoSymbol,
    /// A picture without `picture_width`.
    NoWidth,
    NotTrace(String),
    NotPercent(String),
    NotArea(String),
    NotAngle(String),
    /// An argument that a picture does not have.
    OfDrawings(String),
    /// An argument that only a picture has.
    OfPictures(String),
}

/// In English, for those without a window.
impl std::fmt::Display for Wrong {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Wrong::NotLength(t) => write!(f, "`{t}` is no length (`1mm`)"),
            Wrong::NotSize(t) => write!(f, "`{t}` is no width and height (`12mm 6mm`)"),
            Wrong::NotPosition(t) => write!(f, "`{t}` is no position (`10mm 5mm`)"),
            Wrong::ManyLines => f.write_str("a name has one line"),
            Wrong::TwoSizes => {
                f.write_str("a drawing has the size of its `unit` or that of a box (`fit`), one of the two")
            }
            Wrong::NotSide(t) => write!(f, "`{t}` is no side; there are top and bottom"),
            Wrong::NoSide(target) => write!(f, "an import as `{target}` has no side"),
            Wrong::NetOffCopper => f.write_str("only copper has a net"),
            Wrong::NetOfLines => f.write_str("copper with a net is an area: draw `closed` or `painted`"),
            Wrong::NotDrawn(t) => {
                write!(f, "`{t}` is no way to draw; there are painted, closed and lines")
            }
            Wrong::NotTarget(t) => write!(
                f,
                "a drawing becomes an outline, silkscreen, copper or symbol, not `{t}`"
            ),
            Wrong::NoSymbol => f.write_str("a line of a symbol needs `in`, the symbol it belongs to"),
            Wrong::NoWidth => f.write_str("a picture needs `picture_width`, how wide it becomes (`15mm`)"),
            Wrong::NotTrace(t) => write!(
                f,
                "`{t}` is no way to trace; there are outline, centerline and halftone"
            ),
            Wrong::NotPercent(t) => write!(f, "`{t}` is no brightness from 0 to 100 percent"),
            Wrong::NotArea(t) => write!(f, "`{t}` is no area (`0.05mm2`)"),
            Wrong::NotAngle(t) => write!(f, "`{t}` is no whole number of degrees"),
            Wrong::OfDrawings(name) => write!(f, "a picture has no `{name}`, only a DXF or SVG file"),
            Wrong::OfPictures(name) => write!(f, "`{name}` is about pictures (PNG, JPEG)"),
        }
    }
}

fn wrong(reason: Wrong) -> CommandError {
    CommandError::nothing(Nothing::Drawing(reason))
}

/// `text` as a string of the language.
fn quoted(text: &str) -> Result<String, CommandError> {
    if text.contains(['\n', '\r']) {
        return Err(wrong(Wrong::ManyLines));
    }
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' | '\\' => out.extend(['\\', c]),
            // A brace starts an expression.
            '{' | '}' => out.extend([c, c]),
            c => out.push(c),
        }
    }
    out.push('"');
    Ok(out)
}

/// `12mm`, `0.5in` or a number of millimetres, as the language writes it.
fn length(text: &str) -> Option<String> {
    let text = text.trim();
    let digits = text.trim_end_matches(|c: char| c.is_ascii_alphabetic() || c == 'µ');
    let unit = match &text[digits.len()..] {
        "" => "mm",
        "in" => "inch",
        unit @ ("mm" | "cm" | "m" | "um" | "µm" | "nm" | "mil" | "inch") => unit,
        _ => return None,
    };
    digits.parse::<f64>().ok().filter(|v| v.is_finite())?;
    Some(format!("{digits}{unit}"))
}

/// A length as [`length`] reads it, in nanometers.
fn nanometers(text: &str) -> Option<i64> {
    let text = length(text)?;
    let digits = text.trim_end_matches(|c: char| c.is_ascii_alphabetic() || c == 'µ');
    let unit = match &text[digits.len()..] {
        "nm" => 1.0,
        "um" | "µm" => 1e3,
        "mil" => 25_400.0,
        "cm" => 1e7,
        "inch" => 25_400_000.0,
        "m" => 1e9,
        _ => 1e6,
    };
    // A preview; the design computes with the length as it is written.
    digits.parse::<f64>().ok().map(|v| (v * unit).round() as i64)
}

/// `0.05mm2` or a number of square millimetres, as the language writes it.
fn area(text: &str) -> Option<String> {
    let digits = text.trim();
    let digits = digits.strip_suffix("mm2").unwrap_or(digits).trim();
    let value = digits.parse::<f64>().ok()?;
    (value.is_finite() && value >= 0.0).then(|| format!("{digits}mm2"))
}

fn square_micrometers(text: &str) -> Option<i64> {
    let text = area(text)?;
    let value = text.trim_end_matches("mm2").parse::<f64>().ok()?;
    Some((value * 1e6).round() as i64)
}

/// The number an argument states, as a text or as one.
fn whole(args: &Args, name: &str) -> Result<Option<i64>, String> {
    match args.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(n)) => n.as_i64().map(Some).ok_or_else(|| n.to_string()),
        Some(value) => {
            let text = value.as_str().map_or_else(|| value.to_string(), str::to_owned);
            match text.trim().trim_end_matches('%') {
                "" => Ok(None),
                digits => digits.trim().parse().map(Some).map_err(|_| text.clone()),
            }
        }
    }
}

/// Whether an argument says anything.
fn is_given(args: &Args, name: &str) -> bool {
    match args.get(name) {
        None | Some(Value::Null | Value::Bool(false)) => false,
        Some(value) => value.as_str().is_none_or(|text| !text.trim().is_empty()),
    }
}

/// What the arguments say about tracing a picture, checked.
struct Tracing<'a> {
    width: &'a str,
    /// One of [`TRACES`].
    trace: &'a str,
    threshold: Option<i64>,
    invert: bool,
    tolerance: Option<&'a str>,
    min_area: Option<&'a str>,
    pitch: &'a str,
    smallest: &'a str,
    angle: Option<i64>,
}

impl<'a> Tracing<'a> {
    fn of(args: &'a Args) -> Result<Tracing<'a>, CommandError> {
        if let Some(name) = OF_DRAWINGS.into_iter().find(|name| is_given(args, name)) {
            return Err(wrong(Wrong::OfDrawings(name.to_owned())));
        }
        let given = |name: &str| text(args, name).map(str::trim).filter(|t| !t.is_empty());
        let size = |name: &str| match given(name) {
            Some(t) if length(t).is_none() => Err(wrong(Wrong::NotLength(t.to_owned()))),
            given => Ok(given),
        };
        let trace = given("trace").unwrap_or(TRACES[0]);
        if !TRACES.contains(&trace) {
            return Err(wrong(Wrong::NotTrace(trace.to_owned())));
        }
        let threshold = whole(args, "threshold").map_err(|t| wrong(Wrong::NotPercent(t)))?;
        if let Some(other) = threshold.filter(|t| !(0..=100).contains(t)) {
            return Err(wrong(Wrong::NotPercent(other.to_string())));
        }
        let min_area = given("min_area");
        if let Some(t) = min_area.filter(|t| area(t).is_none()) {
            return Err(wrong(Wrong::NotArea(t.to_owned())));
        }
        Ok(Tracing {
            width: size("picture_width")?.ok_or_else(|| wrong(Wrong::NoWidth))?,
            trace,
            threshold,
            invert: is_given(args, "invert"),
            tolerance: size("tolerance")?,
            min_area,
            pitch: size("pitch")?.unwrap_or(PITCH),
            smallest: size("smallest")?.unwrap_or(SMALLEST),
            angle: whole(args, "angle").map_err(|t| wrong(Wrong::NotAngle(t)))?,
        })
    }

    /// The call of the picture at `path`. What does not matter to the way it is traced is left out.
    fn call(&self, path: &str) -> String {
        let mut call = format!("import_raster({path}");
        let mut put = |name: &str, value: Option<String>| {
            if let Some(value) = value {
                call.push_str(&format!(", {name}: {value}"));
            }
        };
        put("width", length(self.width));
        let is_halftone = self.trace == "halftone";
        if is_halftone {
            let sizes = [("pitch", self.pitch), ("smallest", self.smallest)];
            let sizes = sizes.map(|(name, of)| format!("{name}: {}", length(of).unwrap_or_default()));
            let angle = self.angle.map(|a| format!(", angle: {a}deg")).unwrap_or_default();
            put("trace", Some(format!("halftone({}{angle})", sizes.join(", "))));
        } else {
            put("trace", (self.trace != TRACES[0]).then(|| self.trace.to_owned()));
            put("threshold", self.threshold.map(|t| format!("{t}%")));
        }
        put("invert", self.invert.then(|| "true".to_owned()));
        if !is_halftone {
            put("tolerance", self.tolerance.and_then(length));
            put("min_area", self.min_area.and_then(area));
        }
        call.push(')');
        call
    }
}

/// Two lengths, `12mm 6mm`, as a point or the size of a box.
fn pair(text: &str) -> Option<String> {
    let parts: Vec<String> = parts(text).map(length).collect::<Option<_>>()?;
    match parts.as_slice() {
        [x, y] => Some(format!("({x}, {y})")),
        _ => None,
    }
}

fn parts(text: &str) -> impl Iterator<Item = &str> {
    text.split([' ', ',', '×']).filter(|p| !p.is_empty())
}

/// What the drawing that `args` of `design.import_drawing` import shows ([`Query::Drawing`]). `data` is the content of a
/// file that is not in the project yet.
pub fn drawing_query(args: &Args, data: Option<Vec<u8>>) -> Result<Query, CommandError> {
    let given = |name: &str| text(args, name).map(str::trim).filter(|t| !t.is_empty());
    let owned = |name: &str| given(name).map(str::to_owned);
    let data = data.map(FileData);
    if is_picture(given("path").unwrap_or_default()) {
        let how = Tracing::of(args)?;
        return Ok(Query::Drawing {
            path: if data.is_some() { None } else { owned("path") },
            data,
            layer: None,
            block: None,
            unit_nm: None,
            fit_width_nm: None,
            fit_height_nm: None,
            width_nm: nanometers(how.width),
            trace: Some(how.trace.to_owned()),
            threshold: how.threshold,
            invert: how.invert.then_some(true),
            tolerance_nm: how.tolerance.and_then(nanometers),
            min_area_um2: how.min_area.and_then(square_micrometers),
            pitch_nm: nanometers(how.pitch),
            smallest_nm: nanometers(how.smallest),
            angle: how.angle,
        });
    }
    let unit_nm = given("unit")
        .map(|t| nanometers(t).ok_or_else(|| wrong(Wrong::NotLength(t.to_owned()))))
        .transpose()?;
    let fit = given("fit")
        .map(|t| {
            let sides: Option<Vec<i64>> = parts(t).map(nanometers).collect();
            match sides.as_deref() {
                Some([width, height]) => Ok((*width, *height)),
                _ => Err(wrong(Wrong::NotSize(t.to_owned()))),
            }
        })
        .transpose()?;
    Ok(Query::Drawing {
        path: if data.is_some() { None } else { owned("path") },
        data,
        layer: owned("layer"),
        block: owned("block"),
        unit_nm,
        fit_width_nm: fit.map(|(width, _)| width),
        fit_height_nm: fit.map(|(_, height)| height),
        width_nm: None,
        trace: None,
        threshold: None,
        invert: None,
        tolerance_nm: None,
        min_area_um2: None,
        pitch_nm: None,
        smallest_nm: None,
        angle: None,
    })
}

/// `logo` of `assets/Logo.svg`: a name of the language.
fn stem(path: &str) -> String {
    let file = path.rsplit('/').next().unwrap_or(path);
    let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
    let name: String = stem
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    let name = name.trim_matches('_');
    match name.chars().next() {
        Some(c) if c.is_ascii_alphabetic() => name.to_owned(),
        _ => format!("drawing_{name}").trim_end_matches('_').to_owned(),
    }
}

/// The name of the project's copy of a file from elsewhere.
pub fn copy_path(name: &str) -> String {
    let name = name
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(name)
        .trim_start_matches('.');
    let name = if name.is_empty() { "drawing" } else { name };
    format!("{FOLDER}/{name}")
}

/// The statement that `args` of the command stand for, with the module it goes into and what it needs in scope there.
fn statement(
    args: &Args,
    free: impl Fn(&str) -> String,
) -> Result<(String, Vec<&'static str>), CommandError> {
    let given = |name: &str| text(args, name).map(str::trim).filter(|t| !t.is_empty());
    let read = |name: &str, of: fn(&str) -> Option<String>, not: fn(String) -> Wrong| {
        let value = given(name).map(|t| of(t).ok_or_else(|| wrong(not(t.to_owned()))));
        value.transpose()
    };
    let path = given("path").unwrap_or_default().trim_start_matches('/');
    let (unit, fit) = (
        read("unit", length, Wrong::NotLength)?,
        read("fit", pair, Wrong::NotSize)?,
    );
    if unit.is_some() && fit.is_some() {
        return Err(wrong(Wrong::TwoSizes));
    }
    let is_picture = is_picture(path);
    let mut call = quoted(&format!("/{path}"))?;
    if is_picture {
        call = Tracing::of(args)?.call(&call);
    } else {
        if let Some(name) = OF_PICTURES.into_iter().find(|name| is_given(args, name)) {
            return Err(wrong(Wrong::OfPictures(name.to_owned())));
        }
        call.insert_str(0, "import_shape(");
        for name in ["layer", "block"] {
            if let Some(value) = given(name) {
                call.push_str(&format!(", {name}: {}", quoted(value)?));
            }
        }
        for (name, value) in [("unit", unit), ("fit", fit)] {
            if let Some(value) = value {
                call.push_str(&format!(", {name}: {value}"));
            }
        }
        call.push(')');
    }

    let target = given("as").unwrap_or_default();
    let bottom = match given("side") {
        None | Some("top") => false,
        Some("bottom") => true,
        Some(other) => return Err(wrong(Wrong::NotSide(other.to_owned()))),
    };
    let on_a_side = matches!(target, "silkscreen" | "copper");
    if bottom && !on_a_side {
        return Err(wrong(Wrong::NoSide(target.to_owned())));
    }
    let mut place = String::new();
    if bottom {
        // Read from below, and `at` stays the corner that is lower left for who looks at that side.
        place.push_str(".mirror(axis: y)");
    }
    if let Some(at) = read("at", pair, Wrong::NotPosition)? {
        place.push_str(&format!(".translate(by: {at})"));
    }
    let width = read("width", length, Wrong::NotLength)?;
    let named = |call: String| {
        let name = match given("name") {
            Some(name) => name.to_owned(),
            None => free(&format!(
                "{}_{}",
                stem(path),
                if target == "copper" { "copper" } else { "silk" }
            )),
        };
        format!("let {name} = {call}")
    };
    let side = if bottom { "bottom" } else { "top" };
    let draw = given("draw").unwrap_or(match is_picture || path.to_lowercase().ends_with(".svg") {
        true => "painted",
        false => "lines",
    });
    let text = match target {
        "outline" => format!("board_outline({call}.closed(){place})"),
        "symbol" => format!(
            "stroke({call}{place}, width: {})",
            width.unwrap_or_else(|| "0.25mm".to_owned())
        ),
        "silkscreen" | "copper" => {
            let layer = if target == "copper" {
                side.to_owned()
            } else {
                format!("silk({side})")
            };
            let net = given("net");
            if net.is_some() && target != "copper" {
                return Err(wrong(Wrong::NetOffCopper));
            }
            match (draw, net) {
                ("painted" | "closed", Some(net)) => named(format!(
                    "copper({net}, on: {layer}, shape: {call}.{draw}(){place})"
                )),
                ("painted" | "closed", None) => {
                    named(format!("marking(on: {layer}, shape: {call}.{draw}(){place})"))
                }
                ("lines", None) => {
                    let width = width.unwrap_or_else(|| LINE.to_owned());
                    named(format!("line(on: {layer}, shape: {call}{place}, width: {width})"))
                }
                ("lines", Some(_)) => {
                    return Err(wrong(Wrong::NetOfLines));
                }
                (other, _) => {
                    return Err(wrong(Wrong::NotDrawn(other.to_owned())));
                }
            }
        }
        other => {
            return Err(wrong(Wrong::NotTarget(other.to_owned())));
        }
    };
    let scope = match target {
        "symbol" if is_picture => vec!["std::units::*", "std::geometry::import_raster"],
        "symbol" => vec!["std::units::*", "std::geometry::import_shape"],
        _ => Vec::new(),
    };
    Ok((text, scope))
}

impl<C: Connection> Client<C> {
    /// Puts a file into the project ([`Request::AddFile`]).
    pub fn add_file(&mut self, path: &str, data: Vec<u8>) -> Result<RequestId, ConnectionError> {
        self.send(Request::AddFile {
            path: path.to_owned(),
            data: FileData(data),
        })
    }

    /// The statement `design.import_drawing` writes with `args`, or what is wrong with them.
    pub fn drawing_statement(&self, args: &Args) -> Result<String, CommandError> {
        statement(args, |name| self.free_name(name)).map(|(text, _)| text)
    }

    pub(crate) fn import_drawing(&mut self, args: &Args) -> Result<RequestId, CommandError> {
        let (text, scope) = statement(args, |name| self.free_name(name))?;
        let is_symbol = zap_protocol::command::text(args, "as") == Some("symbol");
        let module = zap_protocol::command::text(args, "in")
            .map(str::trim)
            .filter(|m| !m.is_empty());
        if is_symbol && module.is_none() {
            return Err(wrong(Wrong::NoSymbol));
        }
        let root = self.info().map(|i| i.root.clone()).unwrap_or_default();
        let source = self.replica().text(&root).unwrap_or_default();
        let mut ops: Vec<Operation> = scope
            .into_iter()
            .filter(|path| !imported(source, path) && !imported(source, "std::geometry::*"))
            .map(|path| Operation::AddImport {
                path: path.to_owned(),
                in_component: None,
            })
            .collect();
        ops.push(Operation::SetFact {
            in_component: Some(module.map_or_else(|| self.root(), str::to_owned)),
            facet: Some(if is_symbol { "schematic" } else { "layout" }.to_owned()),
            statement: text,
        });
        self.apply(ops).map_err(|e| CommandError::connection(e))
    }

    /// `name`, or `name2`, `name3`, … when a source has the word already.
    fn free_name(&self, name: &str) -> String {
        let is_word = |c: char| c.is_alphanumeric() || c == '_';
        let taken = |name: &str| {
            let mut texts = self.replica().files.values().map(|f| f.text.as_str());
            texts.any(|text| text.split(|c| !is_word(c)).any(|word| word == name))
        };
        if !taken(name) {
            return name.to_owned();
        }
        let next = (2u32..).map(|n| format!("{name}{n}")).find(|n| !taken(n));
        next.unwrap_or_else(|| name.to_owned())
    }
}
