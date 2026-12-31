//! Which steps of a [`Grid`] a zoom shows, the same for the renderer that draws them and the UI that names
//! them.

use zap_base::num::Nm;

use crate::Grid;

impl Grid {
    /// The three finest steps at least `spacing` pixels apart when a pixel covers `nm_per_pixel`, each a
    /// multiple of the one before: the pitch times 1, 5, 10, 50, 100, … . `None` for a pitch that is not
    /// positive.
    pub fn steps(&self, nm_per_pixel: f64, spacing: f64) -> Option<[Nm; 3]> {
        if self.pitch.0 <= 0 {
            return None;
        }
        let next = |(step, five): (i64, bool)| (step.saturating_mul(if five { 2 } else { 5 }), !five);
        let mut finest = (self.pitch.0, false);
        while (finest.0 as f64) < spacing * nm_per_pixel && finest.0 < i64::MAX / 10 {
            finest = next(finest);
        }
        let second = next(finest);
        Some([Nm(finest.0), Nm(second.0), Nm(next(second).0)])
    }
}

#[cfg(test)]
mod tests;
