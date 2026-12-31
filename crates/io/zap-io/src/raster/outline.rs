//! The edges between ink and ground, by marching squares: the edge is followed from one pair of neighbours, ink here and
//! ground there, to the next, and crosses each pair where the brightness passes the level.

use zap_geom::drawing::{DrawingError, FillRule, MAX_STEPS, Mark, Xy};

use super::ink::{Ink, Pixel, SIDES};
use super::line;

/// An edge keeps clear of the centres of the pixels by this part of their distance: they stay on their sides.
const CLEAR: f64 = 1.0 / 64.0;

pub(super) fn marks(ink: &Ink<'_>, most: f64) -> Result<Vec<Mark>, DrawingError> {
    let mut seen = vec![0u8; ink.set().len()];
    let (mut paths, mut total) = (Vec::new(), 0usize);
    for start in 0..seen.len() {
        let pixel = ink.pixel(start);
        for side in 0..4 {
            if !is_edge(ink, pixel, side) || seen[start] & (1 << side) != 0 {
                continue;
            }
            let ring = ring(ink, pixel, side, &mut seen);
            total += ring.len();
            if total > MAX_STEPS {
                let what = format!("the edges in the picture have more than {MAX_STEPS} points");
                return Err(DrawingError::too_large(what));
            }
            paths.extend(line::path(&line::simplified_ring(&ring, most), true));
        }
    }
    let mark = Mark {
        layers: Vec::new(),
        paths,
        fill: Some(FillRule::EvenOdd),
        pen: None,
    };
    Ok(if mark.paths.is_empty() {
        Vec::new()
    } else {
        vec![mark]
    })
}

fn add(a: Pixel, b: Pixel) -> Pixel {
    (a.0 + b.0, a.1 + b.1)
}

fn is_edge(ink: &Ink<'_>, pixel: Pixel, side: usize) -> bool {
    ink.is_at(pixel) && !ink.is_at(add(pixel, SIDES[side]))
}

/// The ring that crosses between `pixel` and the ground at its `side`.
fn ring(ink: &Ink<'_>, pixel: Pixel, side: usize, seen: &mut [u8]) -> Vec<Xy> {
    let mut points = Vec::new();
    let (mut at, mut to) = (pixel, side);
    loop {
        if let Some(i) = ink.index(at) {
            seen[i] |= 1 << to;
        }
        points.push(crossing(ink, at, SIDES[to]));
        let (left, right) = ((to + 1) % 4, (to + 3) % 4);
        let beside = add(at, SIDES[left]);
        let ahead = add(beside, SIDES[to]);
        (at, to) = if ink.is_at(ahead) {
            (ahead, right)
        } else if ink.is_at(beside) {
            (beside, to)
        } else {
            (at, left)
        };
        if (at, to) == (pixel, side) {
            return points;
        }
    }
}

/// Where the edge passes from the ink at `pixel` towards the ground beside it.
fn crossing(ink: &Ink<'_>, pixel: Pixel, side: Pixel) -> Xy {
    let grey = |p: Pixel| ink.index(p).map(|i| f64::from(ink.picture.grey[i]));
    let part = match (grey(pixel), grey(add(pixel, side))) {
        // Not so at the border of the picture and of what was left out.
        (Some(dark), Some(bright)) if dark < ink.level && bright >= ink.level => {
            ((ink.level - dark) / (bright - dark)).clamp(CLEAR, 1.0 - CLEAR)
        }
        _ => 0.5,
    };
    ink.picture.up((
        pixel.0 as f64 + 0.5 + part * side.0 as f64,
        pixel.1 as f64 + 0.5 + part * side.1 as f64,
    ))
}
