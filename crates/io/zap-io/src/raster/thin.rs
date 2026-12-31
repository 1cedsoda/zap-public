//! The middle of each stroke. Pixels are taken from the ink side by side as long as it holds together the same, which
//! leaves lines of single pixels; those are followed from fork to fork. The width of a line is what the ink around it had.

use zap_base::num::math;
use zap_geom::drawing::{Cap, DrawingError, Join, Mark, Pen, Xy};

use super::ink::{AROUND, Ink, SIDES};
use super::line;

/// A line that ends freely this many times the depth of the ink where it forks off is a corner of the stroke, no branch.
const CORNER: f64 = 1.5;
/// Corners that are gone may leave another one: this often is looked again.
const ROUNDS: usize = 2;

pub(super) fn marks(ink: &Ink<'_>, most: f64) -> Result<Vec<Mark>, DrawingError> {
    let depth = depths(ink);
    let mut skeleton = Skeleton::new(ink);
    skeleton.thin();
    let mut lines = skeleton.lines();
    for _ in 0..ROUNDS {
        if !skeleton.prune(&lines, &depth) {
            break;
        }
        lines = skeleton.lines();
    }
    let marks = lines.iter().filter_map(|line| {
        // The line may run beside the deepest pixels.
        let deepest = |i: &usize| {
            let (x, y) = ink.pixel(*i);
            let near = AROUND.iter().filter_map(|(dx, dy)| ink.index((x + dx, y + dy)));
            near.fold(depth[*i], |most, n| most.max(depth[n]))
        };
        let mut deep: Vec<i64> = line.pixels.iter().map(deepest).collect();
        deep.sort_unstable();
        // Twice the way to the first pixel of the ground is the width and one pixel, or none where the middle of the
        // stroke is between two pixels.
        let width = 2.0 * math::sqrt(deep[deep.len() / 2] as f64) - 0.5;
        let middle = |i: &usize| {
            let (x, y) = ink.pixel(*i);
            ink.picture.up((x as f64 + 0.5, y as f64 + 0.5))
        };
        let points: Vec<Xy> = line.pixels.iter().map(middle).collect();
        let path = match points.as_slice() {
            // A dot: a line of no length would be none.
            [(x, y)] => line::path(&[(x - 0.25, *y), (x + 0.25, *y)], false),
            _ if line.closed => line::path(&line::simplified_ring(&points, most), true),
            _ => line::path(&line::simplified(&points, most), false),
        };
        Some(Mark {
            layers: Vec::new(),
            paths: vec![path?],
            fill: None,
            pen: Some(Pen {
                width,
                cap: Cap::Round,
                join: Join::Round,
            }),
        })
    });
    Ok(marks.collect())
}

/// The square of the distance from each pixel to the nearest one of the ground, beside the picture too (Meijster,
/// Roerdink and Hesselink, 2000).
fn depths(ink: &Ink<'_>) -> Vec<i64> {
    let (width, height) = (ink.picture.width, ink.picture.height);
    let mut out = vec![0i64; width * height];
    for x in 0..width {
        let mut run = 0;
        for i in (x..out.len()).step_by(width) {
            run = if ink.set()[i] { run + 1 } else { 0 };
            out[i] = run;
        }
        run = 0;
        for i in (x..out.len()).step_by(width).rev() {
            run = if ink.set()[i] { run + 1 } else { 0 };
            out[i] = out[i].min(run);
        }
    }
    // Per row the lowest of the parabolas over its columns; the ground beside the picture has one on each side.
    let mut row = vec![0i64; width + 2];
    let mut stack: Vec<(i64, i64)> = Vec::new();
    for line in out.chunks_mut(width) {
        row[1..=width].copy_from_slice(line);
        let at = |column: i64, i: i64| {
            let up = row[i as usize];
            (column - i) * (column - i) + up * up
        };
        let last = width as i64 + 1;
        stack.clear();
        stack.push((0, 0));
        for u in 1..=last {
            while stack.last().is_some_and(|&(i, from)| at(from, i) > at(from, u)) {
                stack.pop();
            }
            let Some(&(i, _)) = stack.last() else {
                stack.push((u, 0));
                continue;
            };
            let (gu, gi) = (row[u as usize], row[i as usize]);
            let from = 1 + (u * u - i * i + gu * gu - gi * gi).div_euclid(2 * (u - i));
            if from <= last {
                stack.push((u, from));
            }
        }
        for column in (1..=width as i64).rev() {
            while stack.len() > 1 && stack.last().is_some_and(|(_, from)| *from > column) {
                stack.pop();
            }
            if let Some(&(i, _)) = stack.last() {
                line[column as usize - 1] = at(column, i);
            }
        }
    }
    out
}

/// Pixels one after the other; of a closed line the last is beside the first.
struct Line {
    pixels: Vec<usize>,
    closed: bool,
}

struct Skeleton<'i, 'p> {
    ink: &'i Ink<'p>,
    set: Vec<bool>,
}

impl Skeleton<'_, '_> {
    fn new<'i, 'p>(ink: &'i Ink<'p>) -> Skeleton<'i, 'p> {
        Skeleton {
            ink,
            set: ink.set().to_vec(),
        }
    }

    fn near(&self, i: usize, side: (i64, i64)) -> Option<usize> {
        let (x, y) = self.ink.pixel(i);
        let near = self.ink.index((x + side.0, y + side.1))?;
        self.set[near].then_some(near)
    }

    fn around(&self, i: usize) -> [bool; 8] {
        AROUND.map(|side| self.near(i, side).is_some())
    }

    /// Whether the ink holds together the same without this pixel, which is no end of a line.
    fn is_spare(&self, i: usize) -> bool {
        let near = self.around(i);
        let ground = |k: usize| u8::from(!near[k % 8]);
        let pieces: u8 = (0..8)
            .step_by(2)
            .map(|k| ground(k) - ground(k) * ground(k + 1) * ground(k + 2))
            .sum();
        pieces == 1 && near.iter().filter(|n| **n).count() > 1
    }

    fn thin(&mut self) {
        let is_border = |of: &Self, i: usize| SIDES.iter().any(|side| of.near(i, *side).is_none());
        let mut border: Vec<usize> = (0..self.set.len())
            .filter(|i| self.set[*i] && is_border(self, *i))
            .collect();
        loop {
            let mut fresh = Vec::new();
            for side in SIDES {
                let open = |i: &&usize| self.set[**i] && self.near(**i, side).is_none();
                let layer: Vec<usize> = border.iter().filter(open).copied().collect();
                for i in layer {
                    if self.is_spare(i) {
                        self.set[i] = false;
                        fresh.extend(SIDES.iter().filter_map(|side| self.near(i, *side)));
                    }
                }
            }
            if fresh.is_empty() {
                // The last pixels may go without leaving a neighbour behind.
                let before = border.len();
                border.retain(|i| self.set[*i]);
                if border.len() == before {
                    return;
                }
                continue;
            }
            border.extend(fresh);
            border.retain(|i| self.set[*i]);
            border.sort_unstable();
            border.dedup();
        }
    }

    /// The pixels a line goes on to: a corner only where no side leads there.
    fn next(&self, i: usize) -> impl Iterator<Item = (usize, usize)> + '_ {
        let near = self.around(i);
        let leads = move |k: &usize| near[*k] && (k.is_multiple_of(2) || !near[k - 1] && !near[(k + 1) % 8]);
        let to = move |k: usize| self.near(i, AROUND[k]).map(|n| (k, n));
        (0..8).filter(leads).filter_map(to)
    }

    fn lines(&self) -> Vec<Line> {
        let mut used = vec![0u8; self.set.len()];
        let mut out = Vec::new();
        let pixels = || (0..self.set.len()).filter(|i| self.set[*i]);
        let follow = |from: usize, used: &mut Vec<u8>, out: &mut Vec<Line>| {
            for (k, first) in self.next(from) {
                if used[from] & (1 << k) != 0 {
                    continue;
                }
                let mut line = vec![from];
                let (mut at, mut towards, mut to) = (from, k, first);
                loop {
                    used[at] |= 1 << towards;
                    used[to] |= 1 << ((towards + 4) % 8);
                    if to == from {
                        break;
                    }
                    line.push(to);
                    at = to;
                    let mut ways = self.next(at);
                    let (a, b, more) = (ways.next(), ways.next(), ways.next());
                    let (Some(a), Some(b), None) = (a, b, more) else {
                        break;
                    };
                    (towards, to) = if used[at] & (1 << a.0) == 0 { a } else { b };
                    if used[at] & (1 << towards) != 0 {
                        break;
                    }
                }
                // Both ends are one fork, or it is a ring; two pixels are none.
                let closed = to == from && line.len() > 2;
                out.push(Line { pixels: line, closed });
            }
        };
        for i in pixels() {
            match self.next(i).count() {
                0 => out.push(Line {
                    pixels: vec![i],
                    closed: false,
                }),
                2 => {}
                _ => follow(i, &mut used, &mut out),
            }
        }
        // What is left are rings.
        for i in pixels() {
            if used[i] == 0 {
                follow(i, &mut used, &mut out);
            }
        }
        out
    }

    /// Takes away the lines that only lead into a corner. Whether there were any.
    fn prune(&mut self, lines: &[Line], depth: &[i64]) -> bool {
        let mut gone: Vec<usize> = Vec::new();
        for line in lines.iter().filter(|l| !l.closed) {
            let (Some(&first), Some(&last)) = (line.pixels.first(), line.pixels.last()) else {
                continue;
            };
            let ways = (self.next(first).count(), self.next(last).count());
            let fork = match ways {
                (1, 3..) => last,
                (3.., 1) => first,
                _ => continue,
            };
            let steps = line.pixels.windows(2).map(|w| {
                let ((ax, ay), (bx, by)) = (self.ink.pixel(w[0]), self.ink.pixel(w[1]));
                math::hypot((ax - bx) as f64, (ay - by) as f64)
            });
            if steps.sum::<f64>() <= CORNER * math::sqrt(depth[fork] as f64) {
                gone.extend(line.pixels.iter().copied().filter(|i| *i != fork));
            }
        }
        for i in &gone {
            self.set[*i] = false;
        }
        !gone.is_empty()
    }
}
