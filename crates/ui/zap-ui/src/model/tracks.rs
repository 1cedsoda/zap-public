//! Tracks on the board as the layout tools know them (`Query::Layout`): which one a click on copper
//! means, and the highlight of a selected one. The board scene picks copper by net only, so a track is
//! found from its nodes and width here.

use zap_base::color::Rgba;
use zap_base::num::{Nm, Point2};
use zap_protocol::query::{LayoutInfo, TrackInfo};
use zap_scene::{Cap, Item, Layer, LayerId, LayerRole, Polyline, Scene};

/// The width a track is drawn with when it states none (the net's class decides on the server).
const DEFAULT_WIDTH_NM: i64 = 250_000;

/// Distance from `p` to the segment `a`–`b`, in nanometres.
fn distance(p: (i64, i64), a: (i64, i64), b: (i64, i64)) -> f64 {
    let (px, py) = (p.0 as f64, p.1 as f64);
    let (ax, ay) = (a.0 as f64, a.1 as f64);
    let (dx, dy) = (b.0 as f64 - ax, b.1 as f64 - ay);
    let len2 = dx * dx + dy * dy;
    let t = if len2 > 0.0 {
        (((px - ax) * dx + (py - ay) * dy) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let (cx, cy) = (ax + t * dx - px, ay + t * dy - py);
    zap_base::num::math::sqrt(cx * cx + cy * cy)
}

fn points(track: &TrackInfo) -> Vec<(i64, i64)> {
    track.nodes.iter().filter_map(|n| n.at).collect()
}

/// The track of `net` (any net when `None`) whose copper lies under `at` within `tolerance`, the nearest
/// one when several do.
pub fn track_at(layout: &LayoutInfo, net: Option<&str>, at: Point2, tolerance: Nm) -> Option<String> {
    let p = (at.x.0, at.y.0);
    layout
        .tracks
        .iter()
        .filter(|t| net.is_none() || t.net.as_deref() == net)
        .filter_map(|t| {
            let half = t.width_nm.unwrap_or(DEFAULT_WIDTH_NM) as f64 / 2.0;
            let d = points(t)
                .windows(2)
                .map(|w| distance(p, w[0], w[1]))
                .fold(f64::INFINITY, f64::min);
            (d <= half + tolerance.0 as f64).then_some((d, t.name.clone()))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)))
        .map(|(_, name)| name)
}

/// Draws the selected track `name` over everything of `scene` in `color`; `false` when it has no copper.
pub fn highlight(scene: &mut Scene, layout: &LayoutInfo, name: &str, color: Rgba) -> bool {
    let Some(track) = layout.tracks.iter().find(|t| t.name == name) else {
        return false;
    };
    let points: Vec<Point2> = points(track)
        .into_iter()
        .map(|(x, y)| Point2 { x: Nm(x), y: Nm(y) })
        .collect();
    if points.len() < 2 {
        return false;
    }
    let next = |f: fn(&Layer) -> i64| scene.layers.values().map(f).max().unwrap_or(0).saturating_add(1);
    let z = i32::try_from(next(|l| i64::from(l.z))).unwrap_or(i32::MAX);
    let elevation = Nm(next(|l| l.elevation.0).saturating_add(20_000));
    let id = LayerId(
        scene
            .layers
            .keys()
            .map(|id| id.0)
            .max()
            .unwrap_or(0)
            .saturating_add(1),
    );
    // Untranslated: the layer panel lists no overlay.
    let mut layer = Layer::new("track selection", LayerRole::Drawing, color, z);
    layer.elevation = elevation;
    layer.items.push(Item::new(Polyline {
        points,
        width: Nm(track.width_nm.unwrap_or(DEFAULT_WIDTH_NM)),
        cap: Cap::Round,
        closed: false,
    }));
    scene.layers.insert(id, layer);
    true
}
