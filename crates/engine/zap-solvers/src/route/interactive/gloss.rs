//! Smoothing: a line keeps its ends and gets shorter or loses bends, never crosses to the other side of
//! foreign copper, and never comes nearer to anything than the rules allow. Arcs stay as they are.

use zap_base::num::Point2;

use super::Posture;
use super::exact::{Cost, along, crosses, direction, length, meet, steps, turn};
use super::path::Path;
use super::view::{Against, Mover, View};
use super::walk::{bend, legs};

/// Corners are not cut shorter than this.
const MIN_CUT: i64 = 20_000;
/// How many segments one shortcut may replace.
const WINDOW: usize = 12;
const ROUNDS: usize = 40;

/// How much of the smoothing a line gets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Extent {
    Full,
    /// Straight runs are merged and sharp corners cut, the course stays.
    KeepCourse,
}

struct Gloss<'s, 'a> {
    view: &'s View<'a>,
    mover: &'s Mover<'s>,
    against: Against,
}

/// Smooths `path` in place; whether anything changed.
pub fn gloss(view: &View<'_>, mover: &Mover<'_>, against: Against, path: &mut Path, extent: Extent) -> bool {
    let g = Gloss { view, mover, against };
    let before = path.clone();
    for _ in 0..ROUNDS {
        let changed = g.merge(path)
            || g.unloop(path)
            || (extent == Extent::Full && g.shortcut(path))
            || g.cut_corner(path);
        if !changed {
            break;
        }
    }
    *path != before
}

impl Gloss<'_, '_> {
    /// Removes one repeated point or point within a straight run.
    fn merge(&self, path: &mut Path) -> bool {
        let p = path.points();
        for i in 0..p.len().saturating_sub(1) {
            if p[i] == p[i + 1] && p.len() > 2 && !path.is_chord(i) {
                let keep = [p[i]];
                path.splice(i, i + 1, &keep);
                return true;
            }
        }
        for i in 1..p.len().saturating_sub(1) {
            let straight = Point2::orientation(p[i - 1], p[i], p[i + 1]).is_eq()
                && steps(p[i - 1], p[i]) + steps(p[i], p[i + 1]) == steps(p[i - 1], p[i + 1]);
            if straight && !path.on_arc(i) {
                let ends = [p[i - 1], p[i + 1]];
                path.splice(i - 1, i + 1, &ends);
                return true;
            }
        }
        false
    }

    /// Cuts off one loop: where the line crosses itself it takes the short way.
    fn unloop(&self, path: &mut Path) -> bool {
        let p = path.points();
        let n = p.len().saturating_sub(1);
        for i in 0..n {
            for j in (i + 2..n).rev() {
                if path.is_chord(i) || path.is_chord(j) {
                    continue;
                }
                let at = if p[i] == p[j + 1] {
                    // Back at an earlier corner.
                    Some(p[i])
                } else if crosses(p[i], p[i + 1], p[j], p[j + 1]) {
                    meet(p[i], p[i + 1], p[j], p[j + 1])
                } else {
                    None
                };
                let Some(at) = at else { continue };
                let short = [p[i], at, p[j + 1]];
                if self.view.path_clear(self.mover, &short, self.against) {
                    path.splice(i, j + 1, &short);
                    return true;
                }
            }
        }
        false
    }

    fn cost(&self, before: Option<Point2>, points: &[Point2], after: Option<Point2>) -> Cost {
        let mut cost = 0;
        let mut last = before.and_then(|b| direction(b, points[0]));
        for w in points.windows(2) {
            cost += length(w[0], w[1]);
            let dir = direction(w[0], w[1]);
            if let Some(d) = dir {
                cost += bend(self.mover.width, last, d);
            }
            last = dir;
        }
        if let (Some(a), Some(b)) = (after, points.last())
            && let Some(d) = direction(*b, a)
        {
            cost += bend(self.mover.width, last, d);
        }
        cost
    }

    /// Replaces one stretch by a shorter one of at most two legs.
    fn shortcut(&self, path: &mut Path) -> bool {
        let p = path.points();
        let n = p.len();
        for span in (2..=WINDOW.min(n.saturating_sub(1))).rev() {
            for i in 0..n - span {
                let j = i + span;
                if (i..j).any(|k| path.is_chord(k)) {
                    continue;
                }
                let before = i.checked_sub(1).map(|k| p[k]);
                let after = p.get(j + 1).copied();
                let old = self.cost(before, &p[i..=j], after);
                let mut best: Option<(Cost, Vec<Point2>)> = None;
                for leg in legs(p[i], p[j], Posture::Diagonal) {
                    let new = if leg == p[j] {
                        vec![p[i], leg]
                    } else {
                        vec![p[i], leg, p[j]]
                    };
                    let cost = self.cost(before, &new, after);
                    if cost < old
                        && best.as_ref().is_none_or(|b| cost < b.0)
                        && self.may_move(&p[i..=j], &new)
                    {
                        best = Some((cost, new));
                    }
                }
                if let Some((_, new)) = best {
                    path.splice(i, j, &new);
                    return true;
                }
            }
        }
        false
    }

    fn may_move(&self, old: &[Point2], new: &[Point2]) -> bool {
        if !self.view.path_clear(self.mover, new, self.against) {
            return false;
        }
        let mut ring: Vec<Point2> = old.to_vec();
        ring.extend(new.iter().rev().skip(1).take(new.len().saturating_sub(2)));
        self.view.nothing_inside(self.mover, &ring, self.against)
    }

    /// Cuts one corner of 90° or sharper to 45°, as far as it goes.
    fn cut_corner(&self, path: &mut Path) -> bool {
        let p = path.points();
        for i in 1..p.len().saturating_sub(1) {
            let (Some(a), Some(b)) = (direction(p[i - 1], p[i]), direction(p[i], p[i + 1])) else {
                continue;
            };
            if turn(a, b) < 2 || turn(a, b) == 4 || path.on_arc(i) {
                continue;
            }
            let (one, two) = (steps(p[i - 1], p[i]), steps(p[i], p[i + 1]));
            let mut cut = one.min(two);
            while cut >= MIN_CUT {
                let (q, r) = (along(p[i - 1], p[i], one - cut), along(p[i], p[i + 1], cut));
                if self.may_move(&[q, p[i], r], &[q, r]) {
                    path.splice(i, i, &[q, r]);
                    return true;
                }
                cut /= 2;
            }
        }
        false
    }
}
