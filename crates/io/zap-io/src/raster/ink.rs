//! Which pixels are ink. Ink holds together over corners, the ground does not, so that a fine line stays one.

use super::Picture;

/// A pixel by column and row, y down; also one beside the picture.
pub(super) type Pixel = (i64, i64);

/// Right, down, left, up.
pub(super) const SIDES: [Pixel; 4] = [(1, 0), (0, 1), (-1, 0), (0, -1)];
/// Clockwise from the right, the sides at even places.
pub(super) const AROUND: [Pixel; 8] = [
    (1, 0),
    (1, 1),
    (0, 1),
    (-1, 1),
    (-1, 0),
    (-1, -1),
    (0, -1),
    (1, -1),
];

pub(super) struct Ink<'p> {
    pub picture: &'p Picture,
    /// What is darker is ink, but for the spots and holes that are left out.
    pub level: f64,
    set: Vec<bool>,
}

impl<'p> Ink<'p> {
    /// Without spots and holes of fewer than `least` pixels.
    pub(super) fn new(picture: &'p Picture, level: f64, least: f64) -> Ink<'p> {
        let set = picture.grey.iter().map(|g| f64::from(*g) < level).collect();
        let mut ink = Ink { picture, level, set };
        if least > 1.0 {
            ink.drop_small(true, least);
            ink.drop_small(false, least);
        }
        ink
    }

    pub(super) fn index(&self, (x, y): Pixel) -> Option<usize> {
        let x = usize::try_from(x).ok().filter(|x| *x < self.picture.width)?;
        let y = usize::try_from(y).ok().filter(|y| *y < self.picture.height)?;
        Some(y * self.picture.width + x)
    }

    pub(super) fn pixel(&self, index: usize) -> Pixel {
        let (x, y) = (index % self.picture.width, index / self.picture.width);
        (x as i64, y as i64)
    }

    /// Beside the picture there is none.
    pub(super) fn is_at(&self, pixel: Pixel) -> bool {
        self.index(pixel).is_some_and(|i| self.set[i])
    }

    pub(super) fn set(&self) -> &[bool] {
        &self.set
    }

    /// Turns the connected pieces of ink, or the holes in it, that are too small into the other.
    fn drop_small(&mut self, ink: bool, least: f64) {
        let step = if ink { 1 } else { 2 };
        let mut seen = vec![false; self.set.len()];
        let mut piece = Vec::new();
        for start in 0..self.set.len() {
            if seen[start] || self.set[start] != ink {
                continue;
            }
            seen[start] = true;
            piece.clear();
            piece.push(start);
            let (mut next, mut is_open) = (0, false);
            while let Some(&at) = piece.get(next) {
                next += 1;
                let (x, y) = self.pixel(at);
                for (dx, dy) in AROUND.iter().step_by(step) {
                    match self.index((x + dx, y + dy)) {
                        Some(i) if !seen[i] && self.set[i] == ink => {
                            seen[i] = true;
                            piece.push(i);
                        }
                        Some(_) => {}
                        None => is_open = true,
                    }
                }
            }
            // The ground at the border is no hole.
            if (piece.len() as f64) < least && (ink || !is_open) {
                for i in &piece {
                    self.set[*i] = !ink;
                }
            }
        }
    }
}
