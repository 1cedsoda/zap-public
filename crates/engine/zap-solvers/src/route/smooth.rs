//! Pulling a grid path taut: of the path's corners, each is joined to the farthest later corner that a
//! straight octilinear run or a two-run elbow (diagonal then straight, or straight then diagonal) reaches
//! through cells that are free, so detours and staircases collapse into long runs. No new joint turns by
//! 135° or more (an acute corner traps etchant), and every kept run goes through cell centres only, like
//! the search's own moves.

pub(crate) type Ij = (i64, i64);

/// The corners of a path of 8-neighbour steps: the first, every point where the direction changes, the
/// last.
pub(crate) fn corners(cells: &[Ij]) -> Vec<Ij> {
    let mut out: Vec<Ij> = Vec::new();
    for p in cells {
        if out.len() >= 2 {
            let a = out[out.len() - 2];
            let b = out[out.len() - 1];
            if dir(a, b) == dir(b, *p) {
                out.pop();
            }
        }
        if out.last() != Some(p) {
            out.push(*p);
        }
    }
    out
}

fn dir(a: Ij, b: Ij) -> Ij {
    ((b.0 - a.0).signum(), (b.1 - a.1).signum())
}

fn octant(d: Ij) -> Option<usize> {
    crate::route::search::DIRS.iter().position(|x| *x == d)
}

/// The turn between two directions in 45° steps (0 to 4).
fn turn(a: Ij, b: Ij) -> usize {
    match (octant(a), octant(b)) {
        (Some(x), Some(y)) => {
            let t = (y + 8 - x) % 8;
            t.min(8 - t)
        }
        _ => 0,
    }
}

fn aligned(a: Ij, b: Ij) -> bool {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    dx == 0 || dy == 0 || dx.abs() == dy.abs()
}

/// Every cell of the octilinear run from `a` to `b`, both included.
pub(crate) fn walk(a: Ij, b: Ij, mut f: impl FnMut(Ij) -> bool) -> bool {
    let d = dir(a, b);
    let mut p = a;
    loop {
        if !f(p) {
            return false;
        }
        if p == b {
            return true;
        }
        p = (p.0 + d.0, p.1 + d.1);
    }
}

/// The corners of `cells` pulled taut through cells `free` accepts for a step in a direction.
pub(crate) fn pull(cells: &[Ij], free: &dyn Fn(Ij, Ij) -> bool) -> Vec<Ij> {
    let pts = corners(cells);
    let n = pts.len();
    if n <= 2 {
        return pts;
    }
    let mut out = vec![pts[0]];
    let mut i = 0;
    while i + 1 < n {
        let prev = (out.len() >= 2).then(|| dir(out[out.len() - 2], out[out.len() - 1]));
        let mut chosen: Option<(usize, Vec<Ij>)> = None;
        for j in (i + 2..n).rev() {
            let next = (j + 1 < n).then(|| dir(pts[j], pts[j + 1]));
            let (a, b) = (pts[i], pts[j]);
            let candidates: Vec<Vec<Ij>> = if aligned(a, b) {
                vec![vec![a, b]]
            } else {
                let (dx, dy) = (b.0 - a.0, b.1 - a.1);
                let k = dx.abs().min(dy.abs());
                let (sx, sy) = (dx.signum(), dy.signum());
                vec![
                    vec![a, (a.0 + sx * k, a.1 + sy * k), b],
                    vec![a, (b.0 - sx * k, b.1 - sy * k), b],
                ]
            };
            for path in candidates {
                let mut dirs: Vec<Ij> = prev.into_iter().collect();
                dirs.extend(path.windows(2).map(|w| dir(w[0], w[1])));
                dirs.extend(next);
                if dirs.windows(2).any(|w| turn(w[0], w[1]) >= 3) {
                    continue;
                }
                if path
                    .windows(2)
                    .all(|w| walk(w[0], w[1], |p| free(p, dir(w[0], w[1]))))
                {
                    chosen = Some((j, path[1..].to_vec()));
                    break;
                }
            }
            if chosen.is_some() {
                break;
            }
        }
        let (j, tail) = chosen.unwrap_or((i + 1, vec![pts[i + 1]]));
        out.extend(tail);
        i = j;
    }
    corners(&out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_staircase_becomes_a_diagonal() {
        let cells: Vec<Ij> = vec![(0, 0), (1, 0), (1, 1), (2, 1), (2, 2), (3, 2), (3, 3)];
        assert_eq!(pull(&cells, &|_, _| true), vec![(0, 0), (3, 3)]);
    }

    #[test]
    fn a_detour_collapses_unless_blocked() {
        // Up, across and down again around a wall at x = 2 that ends at y = 2.
        let mut cells: Vec<Ij> = (0..=3).map(|y| (0, y)).collect();
        cells.extend((1..=4).map(|x| (x, 3)));
        cells.extend((0..=2).rev().map(|y| (4, y)));
        assert_eq!(pull(&cells, &|_, _| true), vec![(0, 0), (4, 0)]);
        let wall = |p: Ij| !(p.0 == 2 && p.1 <= 2);
        let taut = pull(&cells, &|p, _| wall(p));
        assert!(taut.len() > 2, "{taut:?}");
        for w in taut.windows(2) {
            assert!(walk(w[0], w[1], wall), "{taut:?}");
            assert!(aligned(w[0], w[1]));
        }
    }
}
