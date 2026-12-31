//! Pictures of pixels (PNG, JPEG) as drawings: outlines, centre lines or a halftone, how [`Trace`] says.
//!
//! ```text
//! bytes --decode--> brightness --ink--> outline | thin | halftone --> Drawing, a unit is a pixel, y up
//! ```
//!
//! The same bytes and settings give the same curves on every machine: decoders without code for special processors,
//! integers, and of floats only what IEEE 754 rounds one way (`+ - * /` and the square root) or `libm` computes.
//!
//! The deviation is stated, not hoped for. An edge lies where the brightness between two pixels passes the threshold
//! (halfway if both are plain), and [`line::simplified`] keeps within [`Trace::tolerance`] of it: a pixel whose centre is
//! farther than that from an outline is on its right side. A centre line is one pixel less exact, because it runs through
//! pixels.

mod decode;
mod halftone;
mod ink;
mod line;
mod outline;
#[cfg(test)]
mod tests;
mod thin;

use zap_geom::drawing::{Drawing, DrawingError, MAX_BYTES, Mark, Trace, TraceMode};
use zap_geom::value::GeomError;

use ink::Ink;

/// The most pixels of a picture: a sheet of A4 at 600 dpi has 35 million.
pub const MAX_PIXELS: usize = 40_000_000;

/// Whether the file is a picture this module reads.
pub fn is_picture(bytes: &[u8]) -> bool {
    decode::format(bytes).is_some()
}

/// The curves in a picture.
pub fn trace(bytes: &[u8], how: &Trace) -> Result<Drawing, DrawingError> {
    if bytes.len() > MAX_BYTES {
        let what = format!("the file is larger than {} MB", MAX_BYTES >> 20);
        return Err(DrawingError::too_large(what));
    }
    let sizes = [Some(how.width), how.tolerance].into_iter().flatten();
    if sizes.into_iter().any(|size| size.0 < 1) {
        return Err(GeomError::not_positive().into());
    }
    if !(0.0..=1.0).contains(&how.threshold) || !(0.0..f64::INFINITY).contains(&how.min_area) {
        let what = "a threshold is between 0% (black) and 100% (white), and an area not negative";
        return Err(DrawingError::settings(what.to_owned()));
    }
    let format = decode::format(bytes)
        .ok_or_else(|| DrawingError::unreadable("this is neither a PNG nor a JPEG file".to_owned()))?;
    let picture = decode::picture(bytes, format, how.invert)?;
    let pixel = how.width.0 as f64 / picture.width as f64;
    let marks = marks(&picture, how, pixel)?;
    if marks.is_empty() {
        let what = match (how.mode, how.invert) {
            (TraceMode::Halftone { .. }, _) => "no dot is as large as the smallest",
            (_, false) => "nothing in the picture is darker than the threshold",
            (_, true) => "nothing in the picture is brighter than the threshold",
        };
        return Err(DrawingError::settings(what.to_owned()));
    }
    Ok(Drawing {
        format,
        unit: Some(pixel),
        layers: Vec::new(),
        marks,
        blocks: Vec::new(),
        unit_note: None,
        notes: Vec::new(),
        places: Vec::new(),
    })
}

/// What is drawn, a unit being a pixel of `pixel` nanometres.
fn marks(picture: &Picture, how: &Trace, pixel: f64) -> Result<Vec<Mark>, DrawingError> {
    // The brightness is turned round already.
    let share = if how.invert {
        1.0 - how.threshold
    } else {
        how.threshold
    };
    let ink = || Ink::new(picture, share * 255.0, how.min_area / (pixel * pixel));
    let most = |pixels: f64| how.tolerance.map_or(pixels, |t| t.0 as f64 / pixel);
    match how.mode {
        TraceMode::Outline => outline::marks(&ink(), most(0.5)),
        TraceMode::Centerline => thin::marks(&ink(), most(1.0)),
        TraceMode::Halftone {
            pitch,
            smallest,
            angle,
        } => {
            let screen = halftone::Screen {
                pitch: pitch.0 as f64 / pixel,
                smallest: smallest.0 as f64 / pixel,
                angle: angle.0 as f64 / 1e6,
            };
            halftone::marks(picture, &screen)
        }
    }
}

/// The brightness of every pixel, row by row from the top: 0 is black, 255 white.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Picture {
    width: usize,
    height: usize,
    grey: Vec<u8>,
}

impl Picture {
    /// The place of a point in pixels, y down, as the drawing has it: y up.
    fn up(&self, (x, y): (f64, f64)) -> (f64, f64) {
        (x, self.height as f64 - y)
    }
}
