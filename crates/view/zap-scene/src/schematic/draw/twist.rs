//! Differential pairs drawn as twisted wire.

use super::*;

/// One stretch where the two nets of a differential pair run side by side one square apart, drawn
/// twisted: `mid` is the line between their tracks (straight runs and the arcs of nested corners), `side`
/// is +1 when the first net's track lies left of it (seen along `mid`), -1 when right.
#[derive(Clone, Debug)]
pub(crate) struct Twist {
    pub mid: Vec<Xy>,
    pub side: i64,
}

/// Draws a twisted pair: two strands swinging from track to track across `mid`, half a square to each
/// side, in long even half twists so each strand ends on the track it began on. Where they cross, one
/// lies in front on a soft gap like a hop, alternating, so it reads as rendered twisted wire.
#[allow(clippy::too_many_arguments)]
pub(crate) fn twist(
    painter: &mut Painter,
    t: &Twist,
    colors: (Rgba, Rgba),
    picks: (Option<PickId>, Option<PickId>),
    width: i64,
    m: Metrics,
) {
    let g = m.g;
    if t.mid.len() < 2 {
        return;
    }
    // Arc length at each point of `mid`, and the normal there (left of the way, ten-thousandths): the
    // mean of the chords' normals on both sides, so the strands follow arcs smoothly.
    let mut at = vec![0i64];
    for w in t.mid.windows(2) {
        at.push(at.last().copied().unwrap_or(0) + chord(w[0], w[1]));
    }
    let total = at.last().copied().unwrap_or(0);
    if total <= 0 {
        return;
    }
    let chord_normals: Vec<Xy> = t
        .mid
        .windows(2)
        .map(|w| normalized((-(w[1].1 - w[0].1), w[1].0 - w[0].0)))
        .collect();
    let normals: Vec<Xy> = (0..t.mid.len())
        .map(|k| {
            let before = k.checked_sub(1).and_then(|j| chord_normals.get(j)).copied();
            let after = chord_normals.get(k).copied();
            match (before, after) {
                (Some(a), Some(b)) => normalized(add(a, b)),
                (Some(n), None) | (None, Some(n)) => n,
                (None, None) => (0, 0),
            }
        })
        .collect();
    // An even number of half twists of about one and a half squares each.
    let n = (total + 3 * g / 4) / (3 * g / 2);
    let halves = ((n + 1) / 2 * 2).max(2);
    let half = total / halves;
    // Two sine waves a quarter square to each side of the middle; over the first and last half twist
    // they ease out to the tracks, half a square to each side, so they join them level.
    let amp = g / 4;
    let ease = |u: i64| {
        let t = u.min(total - u).max(0);
        if t >= half {
            0
        } else {
            (10_000 + cos_pi(t, half)) / 2
        }
    };
    let step = (half / 24).max(1);
    let mut us: Vec<i64> = (0..total).step_by(usize::try_from(step).unwrap_or(1)).collect();
    us.push(total);
    // The point and normal of `mid` at arc length `u`.
    let locate = |u: i64| -> (Xy, Xy) {
        let j = at
            .partition_point(|&s| s <= u)
            .saturating_sub(1)
            .min(t.mid.len() - 2);
        let len = (at[j + 1] - at[j]).max(1);
        let f = u - at[j];
        let (a, b) = (t.mid[j], t.mid[j + 1]);
        let p = (a.0 + (b.0 - a.0) * f / len, a.1 + (b.1 - a.1) * f / len);
        let (na, nb) = (normals[j], normals[j + 1]);
        let nrm = normalized((na.0 + (nb.0 - na.0) * f / len, na.1 + (nb.1 - na.1) * f / len));
        (p, nrm)
    };
    let strand = |sign: i64| -> Vec<(i64, Xy)> {
        us.iter()
            .map(|&u| {
                let (p, nrm) = locate(u);
                let off = sign * (amp * cos_pi(u * halves, total) + (g / 2 - amp) * ease(u)) / 10_000;
                (u, add(p, (nrm.0 * off / 10_000, nrm.1 * off / 10_000)))
            })
            .collect()
    };
    let strands = [strand(t.side), strand(-t.side)];
    let points = |s: &[(i64, Xy)]| -> Vec<Xy> {
        let mut v: Vec<Xy> = s.iter().map(|p| p.1).collect();
        v.dedup();
        v
    };
    // Both strands lie over whatever runs behind the pair, each on its own gap; the one in front at a
    // crossing once more above.
    let layer = crate::schematic::layers::TWISTS;
    lay_over(painter, layer, &points(&strands[0]), width, colors.0, picks.0);
    lay_over(painter, layer, &points(&strands[1]), width, colors.1, picks.1);
    // At each crossing (the middle of a half twist) one strand lies in front, alternating.
    // The piece in front runs from one extreme of the half twist to the other; its gap, shorter, only
    // around the crossing.
    let span = half / 2;
    for h in 0..halves {
        let front = usize::try_from(h % 2).unwrap_or(0);
        let middle = h * half + half / 2;
        let piece: Vec<(i64, Xy)> = strands[front]
            .iter()
            .copied()
            .filter(|(u, _)| (u - middle).abs() <= span)
            .collect();
        let piece = points(&piece);
        if piece.len() < 2 {
            continue;
        }
        let (color, pick) = if front == 0 {
            (colors.0, picks.0)
        } else {
            (colors.1, picks.1)
        };
        lay_over(
            painter,
            crate::schematic::layers::HOPS,
            &piece,
            width,
            color,
            pick,
        );
    }
}
