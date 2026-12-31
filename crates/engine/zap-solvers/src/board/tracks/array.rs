//! Vias side by side where one alone cannot carry what the net is stated to carry.
//!
//! To the router such an array is one via: as wide as a circle around all of them, so what it finds has room for each.
//! Laid, it is the vias, and on both layers the copper from the middle to each.

use zap_base::num::round::round_f64_to_i64;
use zap_base::num::{Nm, Point2, math};
use zap_geom::board::current::vias_for;

use super::{USUAL_KELVIN, VIA_HOLE_GAP};
use crate::route::{ViaChoice, ViaRule};

/// The places of `count` vias around a middle, those of a triangular grid that lie closest together, so the circle around
/// them is small: around a via, between two or among three, whichever is smallest.
pub fn places(count: usize, pitch: Nm) -> Vec<Point2> {
    if count <= 1 {
        return vec![Point2::ORIGIN];
    }
    let p = pitch.0 as f64;
    let height = p * math::sqrt(0.75);
    let reach = round_f64_to_i64(math::sqrt(count as f64).ceil()).unwrap_or(1) + 1;
    let mut best: Option<(i64, Vec<Point2>)> = None;
    for middle in [(0.0, 0.0), (p / 2.0, 0.0), (p / 2.0, height / 3.0)] {
        let mut around: Vec<(i64, Point2)> = Vec::new();
        for row in -reach..=reach {
            for column in -reach..=reach {
                let shift = if row.rem_euclid(2) == 1 { 0.5 } else { 0.0 };
                let x = (column as f64 + shift) * p - middle.0;
                let y = row as f64 * height - middle.1;
                let snapped = |v: f64| Nm(round_f64_to_i64(v).unwrap_or(0));
                let far = round_f64_to_i64(math::hypot(x, y)).unwrap_or(i64::MAX);
                around.push((far, Point2::new(snapped(x), snapped(y))));
            }
        }
        // Places as far from the middle differ by rounding only; then their order decides.
        around.sort_by_key(|(far, at)| ((far + 5) / 10, at.y, at.x));
        around.truncate(count);
        let radius = around.iter().map(|(far, _)| (far + 5) / 10).max().unwrap_or(0);
        if best.as_ref().is_none_or(|(b, _)| radius < *b) {
            best = Some((radius, around.into_iter().map(|(_, at)| at).collect()));
        }
    }
    best.map_or_else(Vec::new, |(_, at)| at)
}

/// The vias that `amperes` need in place of one `via`, by where they lie around it.
pub fn of(via: &ViaChoice, amperes: Option<f64>) -> Vec<Point2> {
    let count = amperes.map_or(1, |a| vias_for(a, via.drill, USUAL_KELVIN));
    places(count, pitch(via))
}

fn pitch(via: &ViaChoice) -> Nm {
    Nm((via.drill.0 + VIA_HOLE_GAP.0).max(via.diameter.0))
}

/// Makes each via of a rule as wide as the array that stands for it, and keeps the holes of two arrays apart.
pub fn widen(rule: &mut ViaRule, amperes: f64) {
    let mut most = 0;
    let areas = rule.elsewhere.iter_mut().flat_map(|area| &mut area.choices);
    for via in rule.choices.iter_mut().chain(areas) {
        let far = of(via, Some(amperes)).into_iter();
        let reach = far
            .map(|p| math::hypot(p.x.0 as f64, p.y.0 as f64))
            .fold(0.0, f64::max);
        let reach = round_f64_to_i64(reach.ceil()).unwrap_or(0);
        via.diameter = Nm(via.diameter.0.saturating_add(2 * reach));
        most = most.max(reach);
    }
    rule.spacing = Nm(rule.spacing.0.saturating_add(2 * most));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn radius(count: usize) -> i64 {
        let at = places(count, Nm(800_000));
        assert_eq!(at.len(), count);
        let far = at.iter().map(|p| math::hypot(p.x.0 as f64, p.y.0 as f64));
        round_f64_to_i64(far.fold(0.0, f64::max) / 1e3).expect("a radius")
    }

    #[test]
    fn arrays_are_as_small_as_a_triangular_grid_allows() {
        assert_eq!([1, 2, 3, 7].map(radius), [0, 400, 462, 800]);
    }

    #[test]
    fn holes_in_an_array_keep_their_distance() {
        for count in 2..30 {
            let at = places(count, Nm(800_000));
            for (i, a) in at.iter().enumerate() {
                for b in &at[i + 1..] {
                    let far = math::hypot((a.x.0 - b.x.0) as f64, (a.y.0 - b.y.0) as f64);
                    assert!(far > 799_990.0, "{count}: {far}");
                }
            }
        }
    }
}
