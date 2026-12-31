//! The exploded view of a board: the planes of the stackup and the parts pulled apart along the height.

use std::collections::BTreeSet;

use zap_base::num::Nm;
use zap_base::num::math::sin_cos;

use crate::{Body, LayerRole, Mesh, Scene};

/// How far two neighbouring planes stand apart at 100 percent: this part of the board's longer side.
const APART: i64 = 20;

/// Pulls the layers and bodies of `scene` apart, by `percent` of the full distance. Every plane goes one step
/// further from the middle of the board than the one before it, the parts one step beyond the outermost plane;
/// the slab stays.
pub fn explode(scene: &mut Scene, percent: i64) {
    let drawn = || scene.layers.values().filter(|l| !l.items.is_empty());
    let copper = || drawn().filter(|l| l.role == LayerRole::Copper);
    let heights = |of: BTreeSet<i64>| Some((*of.first()?, *of.last()?));
    let outer = heights(copper().map(|l| l.elevation.0).collect())
        .or_else(|| heights(drawn().map(|l| l.elevation.0).collect()));
    let (Some((low, high)), Some((min, max))) = (outer, scene.bounds_2d()) else {
        return;
    };
    let span = (max.x.0 - min.x.0).max(max.y.0 - min.y.0);
    let step = i128::from(span) * i128::from(percent.clamp(0, 100)) / i128::from(APART * 100);
    let middle = low / 2 + high / 2;
    let planes: BTreeSet<i64> = drawn().map(|l| l.elevation.0).collect();
    let above: Vec<i64> = planes.iter().copied().filter(|z| *z > middle).collect();
    let below: Vec<i64> = planes.iter().rev().copied().filter(|z| *z < middle).collect();
    let shift = |steps: usize, up: bool| {
        let by = i64::try_from(steps as i128 * step).unwrap_or(i64::MAX);
        if up { by } else { -by }
    };
    // Up to and with the plane at `z`; what lies beyond all planes is one step past them.
    let of = |z: i64| match z.cmp(&middle) {
        std::cmp::Ordering::Equal => 0,
        std::cmp::Ordering::Greater => shift(
            above.iter().position(|plane| *plane >= z).unwrap_or(above.len()) + 1,
            true,
        ),
        std::cmp::Ordering::Less => shift(
            below.iter().position(|plane| *plane <= z).unwrap_or(below.len()) + 1,
            false,
        ),
    };
    // The slab and the barrels of the holes reach from one outer copper plane to the other.
    let moves: Vec<i64> = scene
        .bodies
        .iter()
        .map(
            |body| match scene.meshes.get(&body.mesh).and_then(|m| reach(m, body)) {
                Some((bottom, top)) if bottom < middle && top > middle => 0,
                Some((bottom, top)) => of(bottom / 2 + top / 2),
                None => 0,
            },
        )
        .collect();
    let lifted: Vec<i64> = scene.layers.values().map(|l| of(l.elevation.0)).collect();
    for (body, by) in scene.bodies.iter_mut().zip(moves) {
        let z = &mut body.transform.translation[2];
        *z = Nm(z.0.saturating_add(by));
    }
    for (layer, by) in scene.layers.values_mut().zip(lifted) {
        layer.elevation = Nm(layer.elevation.0.saturating_add(by));
    }
}

/// The lowest and highest point of a placed mesh.
pub(crate) fn reach(mesh: &Mesh, body: &Body) -> Option<(i64, i64)> {
    let [about_x, about_y, _] = body.transform.rotation.map(|a| sin_cos(a.to_radians_f64()));
    let mesh = mesh.whole();
    let heights = mesh.positions.iter().map(|p| {
        let [x, y, z] = p.map(f64::from);
        let turned = y * about_x.0 + z * about_x.1;
        let height = turned * about_y.1 - x * about_y.0;
        (height * 1e6) as i64
    });
    let lift = body.transform.translation[2].0;
    let (low, high) = heights.fold(None, |found: Option<(i64, i64)>, z| match found {
        None => Some((z, z)),
        Some((low, high)) => Some((low.min(z), high.max(z))),
    })?;
    Some((low.saturating_add(lift), high.saturating_add(lift)))
}

#[cfg(test)]
mod tests;
