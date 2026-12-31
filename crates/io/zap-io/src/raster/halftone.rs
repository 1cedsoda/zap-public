//! A halftone: dots on a turned grid through the middle of the picture. They never touch, so a fab that can make the
//! smallest dot and the smallest gap can make all.

use zap_base::num::math;
use zap_geom::drawing::{Affine, DrawingError, Ellipse, FillRule, Mark, Path, Step};
use zap_geom::value::GeomError;

use super::Picture;

/// More are no picture on a board, and every rule would look at each.
const MAX_DOTS: usize = 50_000;

/// In pixels and degrees.
pub(super) struct Screen {
    pub pitch: f64,
    pub smallest: f64,
    pub angle: f64,
}

pub(super) fn marks(picture: &Picture, screen: &Screen) -> Result<Vec<Mark>, DrawingError> {
    let Screen { pitch, smallest, .. } = *screen;
    if pitch.min(smallest) <= 0.0 {
        return Err(GeomError::not_positive().into());
    }
    if pitch < 2.0 * smallest {
        let what = "a cell of the halftone has no room for its smallest dot and as much of a gap";
        return Err(DrawingError::settings(what.to_owned()));
    }
    let (width, height) = (picture.width as f64, picture.height as f64);
    let cells = width * height / (pitch * pitch);
    if cells > MAX_DOTS as f64 {
        let what = format!("the halftone has more than {MAX_DOTS} dots; make its pitch larger");
        return Err(DrawingError::settings(what));
    }
    let place = Affine::scale(pitch)
        .then(&Affine::rotate_degrees(screen.angle))
        .then(&Affine::translate(width / 2.0, height / 2.0));
    let reach = (math::hypot(width, height) / 2.0 / pitch).ceil() as i64;
    let mut paths = Vec::new();
    for row in -reach..=reach {
        for column in -reach..=reach {
            let (x, y) = place.point((column as f64, row as f64));
            if !(0.0..=width).contains(&x) || !(0.0..=height).contains(&y) {
                continue;
            }
            let dark = darkness(picture, (x, height - y), pitch);
            let size = (pitch - smallest) * math::sqrt(dark);
            if size < smallest {
                continue;
            }
            let dot = Ellipse::circle((x, y), size / 2.0, 0.0, 360.0);
            paths.push(Path {
                start: dot.start(),
                steps: vec![Step::arc(dot)],
                closed: true,
            });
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

/// How dark the square with this side around a point is on average, y down: 0 is white, 1 black. Of a square smaller than
/// a pixel the one it lies in counts.
fn darkness(picture: &Picture, (x, y): (f64, f64), side: f64) -> f64 {
    let span = |middle: f64, size: usize| {
        let most = size.saturating_sub(1);
        // The pixels whose centres are inside.
        let from = (middle - side / 2.0 - 0.5).ceil().max(0.0) as usize;
        let to = ((middle + side / 2.0 - 0.5).ceil().max(0.0) as usize).min(size);
        if from < to {
            from..to
        } else {
            let one = (middle.max(0.0) as usize).min(most);
            one..one + 1
        }
    };
    let columns = span(x, picture.width);
    let (mut sum, mut count) = (0u64, 0u64);
    for row in span(y, picture.height) {
        let row = &picture.grey[row * picture.width..][columns.clone()];
        sum += row.iter().map(|g| u64::from(255 - g)).sum::<u64>();
        count += row.len() as u64;
    }
    sum as f64 / (255 * count.max(1)) as f64
}
