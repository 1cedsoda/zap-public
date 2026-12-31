use zap_base::num::{Angle, Nm};

/// How a picture of pixels becomes curves ([`DrawingReader::trace`](super::DrawingReader::trace)). A pixel is ink if it is
/// darker than the threshold.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Trace {
    /// The width of the whole picture; its height follows. The lower left corner is the origin.
    pub width: Nm,
    pub mode: TraceMode,
    /// The brightness that divides ink from ground, from 0 (black) to 1 (white).
    pub threshold: f64,
    /// What is brighter is ink instead, and what is transparent is dark.
    pub invert: bool,
    /// How far a line may be from the one in the picture. By default half a pixel, for a centre line one.
    pub tolerance: Option<Nm>,
    /// Spots of ink, and holes in it, with a smaller area (nm²) are left out.
    pub min_area: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TraceMode {
    /// The edges between ink and ground, filled.
    Outline,
    /// A line along the middle of each stroke, as wide as the stroke.
    Centerline,
    /// Dots on a grid. The area of each is proportional to the darkness of its cell, whatever the threshold; in a black
    /// one the dot leaves `smallest` to the next.
    Halftone {
        pitch: Nm,
        /// The diameter of the smallest dot, and the gap between two of the largest.
        smallest: Nm,
        angle: Angle,
    },
}
