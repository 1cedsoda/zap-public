//! Drawings read from files of other programs (DXF, SVG) or traced in pictures (PNG, JPEG): the port of their readers
//! ([`DrawingReader`]) and what a reader says ([`Drawing`]): paths in units of the drawing, y up, with their layers and
//! how they are painted.
//!
//! Coordinates are floats here because the scale is chosen later: [`Drawing::shape`] picks a layer, scales, and rounds
//! each coordinate once to whole nanometres. The result is a [`Drawn`](crate::value::Drawn), a value of the geometry kernel.

mod error;
mod path;
mod trace;

use zap_base::num::Nm;

use crate::mech::exchange::Station;
use crate::value::{Drawn, GeomError};

pub use error::{DrawingError, DrawingErrorKind};
pub(crate) use path::chords;
pub use path::{Affine, Bounds, Ellipse, Nurbs, Path, Step, Xy};
pub use trace::{Trace, TraceMode};

/// The largest file a reader takes, and the most paths and steps it returns: blocks and `use` can multiply a small file.
pub const MAX_BYTES: usize = 64 << 20;
pub const MAX_STEPS: usize = 2_000_000;
/// No coordinate of a drawing is larger, so sums and products stay finite.
pub const MAX_COORDINATE: f64 = 1e15;

/// Reads drawings. The format follows from the content; equal bytes give an equal answer.
pub trait DrawingReader: Send + Sync {
    fn read(&self, bytes: &[u8]) -> Result<Drawing, DrawingError>;

    /// The curves in a picture of pixels. A unit of the drawing is a pixel.
    fn trace(&self, bytes: &[u8], how: &Trace) -> Result<Drawing, DrawingError>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Format {
    Dxf,
    Svg,
    /// The layers are those of [`crate::mech::exchange::Message`].
    Idx,
    /// Traced; without layers and blocks.
    Png,
    Jpeg,
}

/// What a file draws, blocks and references resolved.
#[derive(Clone, Debug, PartialEq)]
pub struct Drawing {
    pub format: Format,
    /// The nanometres of one unit, if the file says so.
    pub unit: Option<f64>,
    pub layers: Vec<Layer>,
    pub marks: Vec<Mark>,
    /// The definitions of blocks (DXF) by name, each in its own coordinates.
    pub blocks: Vec<(String, Vec<Mark>)>,
    /// Why [`Drawing::unit`] is a guess, if it is one.
    pub unit_note: Option<String>,
    pub notes: Vec<Note>,
    /// Where parts stand by each of their names, in a board from mechanical design (IDX).
    pub places: Vec<(String, Station)>,
}

/// Something the file holds and the reader left out or simplified, for people.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    pub text: String,
    /// The lines differ from what other programs show. Texts and dimensions that are left out are no lines.
    pub differs: bool,
}

/// A layer of a DXF file, or an element of an SVG file with an `id` or a label.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layer {
    pub name: String,
    /// A second name: the label that Inkscape shows for a layer.
    pub label: Option<String>,
    /// Off, frozen or `display: none`: drawn only if it is asked for by name.
    pub shown: bool,
    /// Holds several objects: a layer, or an SVG group. An object of its own is found by its `id` as well.
    pub group: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FillRule {
    EvenOdd,
    NonZero,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Cap {
    Butt,
    Round,
    Square,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Join {
    Round,
    Bevel,
    /// With the limit of the ratio of miter length and width.
    Miter(f64),
}

/// The pen, in units of the drawing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pen {
    pub width: f64,
    pub cap: Cap,
    pub join: Join,
}

/// The paths of one object, painted together. Without fill and pen it is geometry only, as everything in a DXF file but
/// hatches, solids and wide polylines.
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    /// The layers around it by number, the outermost first.
    pub layers: Vec<u32>,
    pub paths: Vec<Path>,
    pub fill: Option<FillRule>,
    pub pen: Option<Pen>,
}

/// How large a drawing becomes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Size {
    /// By the unit the file states, else millimetres.
    Own,
    /// The nanometres of one unit.
    Unit(f64),
    /// As large as fits into a box of this width and height, with the lower left corner of what is drawn at the origin.
    /// Lines count, not the width of pens.
    Fit(Nm, Nm),
}

/// Which part of a drawing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pick<'p> {
    /// A layer by name or label; every shown one if `None`.
    pub layer: Option<&'p str>,
    /// A block instead of what the file draws.
    pub block: Option<&'p str>,
    pub size: Size,
}

impl Default for Pick<'_> {
    fn default() -> Self {
        Pick {
            layer: None,
            block: None,
            size: Size::Own,
        }
    }
}

impl Drawing {
    /// The nanometres of a millimetre, what a unit is where the file does not say.
    pub const DEFAULT_UNIT: f64 = 1e6;

    /// The picked part as a value in nanometres.
    pub fn shape(&self, pick: &Pick<'_>) -> Result<Drawn, DrawingError> {
        let marks = self.picked(pick.layer, pick.block)?;
        let own = self.unit.unwrap_or(Drawing::DEFAULT_UNIT);
        let place = match pick.size {
            Size::Own => Affine::scale(own),
            Size::Unit(unit) => Affine::scale(unit),
            Size::Fit(w, h) => fit(&bounds(&marks), w, h)?,
        };
        Drawn::new(&marks, &place)
    }

    /// The box around the picked part, in units of the drawing.
    pub fn bounds(&self, layer: Option<&str>, block: Option<&str>) -> Result<Bounds, DrawingError> {
        Ok(bounds(&self.picked(layer, block)?))
    }

    fn picked(&self, layer: Option<&str>, block: Option<&str>) -> Result<Vec<&Mark>, DrawingError> {
        let marks = match block {
            None => &self.marks,
            Some(name) => {
                let mut names = self.blocks.iter().map(|(n, _)| n.as_str());
                let at = names.position(|n| self.same(n, name)).ok_or_else(|| {
                    let known = self.blocks.iter().map(|(n, _)| n.as_str());
                    DrawingError::no_block(name.to_owned(), listed(known))
                })?;
                &self.blocks[at].1
            }
        };
        let named = |l: &Layer| {
            let label = l.label.as_deref();
            layer.is_some_and(|name| self.same(&l.name, name) || label.is_some_and(|l| self.same(l, name)))
        };
        let chosen: Vec<bool> = self.layers.iter().map(named).collect();
        if let Some(name) = layer
            && !chosen.contains(&true)
        {
            let known = self.layers.iter().map(|l| l.label.as_deref().unwrap_or(&l.name));
            return Err(DrawingError::no_layer(name.to_owned(), listed(known)));
        }
        let shown = |i: &u32| self.layers.get(*i as usize).is_none_or(|l| l.shown);
        let picked = marks.iter().filter(|mark| {
            // What is hidden inside a layer stays hidden when the layer is asked for.
            let below = match layer {
                None => 0,
                Some(_) => {
                    let is = |i: &u32| chosen.get(*i as usize).copied().unwrap_or(false);
                    match mark.layers.iter().position(is) {
                        Some(at) => at + 1,
                        None => return false,
                    }
                }
            };
            mark.layers[below..].iter().all(shown)
        });
        let picked: Vec<&Mark> = picked.collect();
        if picked.is_empty() {
            let notes: Vec<&str> = self.notes.iter().map(|n| n.text.as_str()).collect();
            return Err(DrawingError::empty(notes.join("; ")));
        }
        Ok(picked)
    }

    /// Names in DXF files do not distinguish case, ids in SVG files do.
    fn same(&self, a: &str, b: &str) -> bool {
        match self.format {
            Format::Dxf => a.to_lowercase() == b.to_lowercase(),
            _ => a == b,
        }
    }
}

/// The first few names for a message.
fn listed<'n>(names: impl Iterator<Item = &'n str>) -> String {
    let mut out: Vec<String> = names.take(9).map(|n| format!("`{n}`")).collect();
    if out.len() == 9 {
        out[8] = "…".to_owned();
    }
    out.join(", ")
}

fn bounds(marks: &[&Mark]) -> Bounds {
    let mut all = Bounds::default();
    for path in marks.iter().flat_map(|m| &m.paths) {
        path.extend(&mut all);
    }
    all
}

fn fit(bounds: &Bounds, w: Nm, h: Nm) -> Result<Affine, DrawingError> {
    if w.0 < 1 || h.0 < 1 {
        return Err(GeomError::not_positive().into());
    }
    let nothing = || DrawingError::empty(String::new());
    let (min, max) = bounds.corners().ok_or_else(nothing)?;
    let ratio = |of: Nm, size: f64| (size > 0.0).then(|| of.0 as f64 / size);
    let (x, y) = (ratio(w, max.0 - min.0), ratio(h, max.1 - min.1));
    let scale = match (x, y) {
        (Some(x), Some(y)) => x.min(y),
        (Some(one), None) | (None, Some(one)) => one,
        (None, None) => return Err(nothing()),
    };
    Ok(Affine::translate(-min.0, -min.1).then(&Affine::scale(scale)))
}
