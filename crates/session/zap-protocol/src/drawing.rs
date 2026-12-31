//! Files of other programs in a project: their bytes on the wire ([`FileData`]) and what a drawing among them shows
//! ([`DrawingInfo`]).

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// The board that electrical and mechanical design last agreed on, as an IDX file of the project.
pub const BOARD_FILE: &str = "mech/board.idx";

/// The largest file from outside that a session takes: a message to it holds 16 MB, and base64 makes four bytes of three.
pub const MAX_FILE: usize = 11 << 20;

/// A message from mechanical design ([`crate::Request::Exchange`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Exchange {
    /// What people call the file; without `data` its path in the project.
    pub name: String,
    /// An IDX file, the whole board or what changed, or the board file (`.emn`) of IDF 3.0; at most [`MAX_FILE`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<FileData>,
}

/// The content of a file; base64 in JSON.
#[derive(Clone, PartialEq, Eq)]
pub struct FileData(pub Vec<u8>);

impl core::fmt::Debug for FileData {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "FileData({} bytes)", self.0.len())
    }
}

impl Serialize for FileData {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&STANDARD.encode(&self.0))
    }
}

impl<'de> Deserialize<'de> for FileData {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<FileData, D::Error> {
        let text = String::deserialize(deserializer)?;
        STANDARD
            .decode(text)
            .map(FileData)
            .map_err(|e| serde::de::Error::custom(format!("this is no base64: {e}")))
    }
}

#[cfg(feature = "schema")]
impl schemars::JsonSchema for FileData {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "FileData".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({ "type": "string", "contentEncoding": "base64" })
    }
}

/// The ways `import_raster` traces a picture, as it names them.
pub const TRACES: &[&str] = &["outline", "centerline", "halftone"];

/// Whether `path` names a picture of pixels, which is traced (`import_raster`), and no drawing of lines.
pub fn is_picture(path: &str) -> bool {
    let path = path.to_lowercase();
    [".png", ".jpg", ".jpeg"]
        .iter()
        .any(|ending| path.ends_with(ending))
}

/// The answer to [`crate::Query::Drawing`]: what is in the file, and the picked part of it in nanometers as
/// `import_shape` or `import_raster` gives it, y up.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct DrawingInfo {
    /// `dxf`, `svg`, `idx`, `png` or `jpeg`.
    pub format: String,
    pub layers: Vec<DrawingLayer>,
    pub blocks: Vec<String>,
    /// The length of one unit as the file states it (`25.4mm`), or what is taken for it; of a picture that of a pixel.
    pub unit: String,
    /// Why `unit` is a guess, if it is one.
    pub unit_note: Option<String>,
    /// What the file holds and is left out or simplified.
    pub notes: Vec<String>,
    /// The lower left corner of the lines.
    pub min: (i64, i64),
    /// The upper right corner of the lines.
    pub max: (i64, i64),
    pub lines: Vec<DrawnLine>,
    /// What is painted, as areas: the outer ring first, then the holes.
    pub painted: Vec<Vec<Vec<(i64, i64)>>>,
    /// Why the lines enclose no area, if they do not (`closed`).
    pub not_closed: Option<String>,
    /// Why nothing is painted, if nothing is (`painted`).
    pub not_painted: Option<String>,
    /// The drawing has more points than an answer holds; the rest is missing in `lines` and `painted`.
    pub cut: bool,
}

/// A layer of a DXF file, or a group or object of an SVG file that has a name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct DrawingLayer {
    /// What `layer` of `import_shape` takes.
    pub name: String,
    /// What the drawing program shows for it.
    pub label: Option<String>,
    /// Hidden ones are drawn only when they are picked.
    pub shown: bool,
    /// Holds several objects.
    pub group: bool,
}

/// A line of a drawing; curves as chords.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct DrawnLine {
    pub points: Vec<(i64, i64)>,
    pub closed: bool,
}
