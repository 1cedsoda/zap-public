//! What the discs around the cells of a route cover. A disc of some millimeters has thousands of cells and lies on the one
//! before it but for a rim, so only the ends of its rows are noted; the cells are read off once at the end.

use crate::route::smooth::Ij;

/// The rows of a disc: how far each is from the middle, and how far it reaches to both sides.
pub(super) type Rows = Vec<(i64, i64)>;

/// The rows of `disc`, the cells of a disc by row.
pub(super) fn rows(disc: &[(i32, i32)]) -> Rows {
    let mut rows = Rows::new();
    for &(di, dj) in disc {
        let (di, dj) = (i64::from(di), i64::from(dj));
        match rows.last_mut() {
            Some((j, half)) if *j == dj => *half = (*half).max(di),
            _ => rows.push((dj, di.abs())),
        }
    }
    rows
}

/// Discs laid over each other on a grid.
#[derive(Default)]
pub(super) struct Stamp {
    size: (i64, i64),
    /// `[row][column]`, a column more than there are cells: how many discs begin there, less those that ended before.
    steps: Vec<i32>,
    /// By row the first column with a step and the last one; the first after the last where there is none.
    ends: Vec<(i64, i64)>,
}

const NONE: (i64, i64) = (i64::MAX, i64::MIN);

impl Stamp {
    pub fn new(nx: usize, ny: usize) -> Stamp {
        let size = |n: usize| i64::try_from(n).unwrap_or(0);
        Stamp {
            size: (size(nx), size(ny)),
            steps: vec![0; (nx + 1) * ny],
            ends: vec![NONE; ny],
        }
    }

    pub fn disc(&mut self, (i, j): Ij, rows: &[(i64, i64)]) {
        let (nx, ny) = self.size;
        for (dj, half) in rows {
            let row = j + dj;
            let (from, to) = ((i - half).max(0), (i + half + 1).min(nx));
            if !(0..ny).contains(&row) || from >= to {
                continue;
            }
            let start = row * (nx + 1);
            self.steps[(start + from) as usize] += 1;
            self.steps[(start + to) as usize] -= 1;
            let ends = &mut self.ends[row as usize];
            *ends = (ends.0.min(from), ends.1.max(to));
        }
    }

    /// Tells `f` every covered cell once, in order, and wipes them.
    pub fn take(&mut self, mut f: impl FnMut(usize)) {
        let nx = self.size.0 as usize;
        for (j, ends) in self.ends.iter_mut().enumerate() {
            let (from, to) = std::mem::replace(ends, NONE);
            if from > to {
                continue;
            }
            let (from, to) = (from as usize, to as usize);
            let mut depth = 0;
            for (i, step) in self.steps[j * (nx + 1)..][from..=to].iter_mut().enumerate() {
                depth += std::mem::take(step);
                if depth > 0 {
                    f(j * nx + from + i);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    /// The cells closer to the middle than `r`.
    fn disc(r: i32) -> Vec<(i32, i32)> {
        let all = (-r..=r).flat_map(|j| (-r..=r).map(move |i| (i, j)));
        all.filter(|(i, j)| i * i + j * j < r * r).collect()
    }

    #[test]
    fn covers_what_the_discs_cover_cell_by_cell() {
        let (nx, ny) = (23_i64, 17_i64);
        let mut stamp = Stamp::new(23, 17);
        // Over every edge and corner, apart and on top of each other; the second round finds nothing of the first.
        let rounds: [&[(Ij, i32)]; 3] = [
            &[
                ((0, 0), 5),
                ((22, 16), 3),
                ((11, 8), 6),
                ((12, 8), 6),
                ((11, 8), 1),
            ],
            &[((22, 0), 9), ((-3, 8), 5), ((30, 30), 4)],
            &[((5, 5), 0)],
        ];
        for round in rounds {
            let mut expected = BTreeSet::new();
            for (at, r) in round {
                stamp.disc(*at, &rows(&disc(*r)));
                for (di, dj) in disc(*r) {
                    let (i, j) = (at.0 + i64::from(di), at.1 + i64::from(dj));
                    if (0..nx).contains(&i) && (0..ny).contains(&j) {
                        expected.insert((j * nx + i) as usize);
                    }
                }
            }
            let mut found = Vec::new();
            stamp.take(|cell| found.push(cell));
            assert_eq!(found, expected.into_iter().collect::<Vec<_>>());
        }
    }
}
