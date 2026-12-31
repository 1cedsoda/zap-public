//! What an end-to-end test needs to see of a canvas without reading pixels: per drawn frame the view, the
//! revision it shows, the findings counts and, for every pin, port, instance and pad, a point on screen
//! that picks exactly it (so a test clicks or drags where a person would). The shells print it as one JSON
//! line when started with the `probe` option (`?probe=1`, `--probe`).

use std::fmt::Write as _;

use zap_base::num::{Nm, Point2};
use zap_client::layout::overlay::Broken;
use zap_client::view::Shown;
use zap_protocol::scene::{Pick, PickKind, SceneSnapshot};
use zap_scene::Shape;

use super::findings::Counts;

/// A point that picks `name`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Anchor {
    pub kind: PickKind,
    pub name: String,
    pub at: Point2,
}

/// Kinds a test clicks on.
pub const KINDS: [PickKind; 5] = [
    PickKind::Instance,
    PickKind::Pin,
    PickKind::Port,
    PickKind::Pad,
    PickKind::Net,
];

/// At most this many anchors per frame: enough for the examples, bounded for large designs.
pub const LIMIT: usize = 600;

/// For each pick of `kinds` (in pick id order, at most [`LIMIT`]): a point on one of its items where
/// [`zap_client::view::pick_at`] answers that pick and nothing on top of it.
pub fn anchors(scene: &SceneSnapshot, tolerance: Nm, kinds: &[PickKind]) -> Vec<Anchor> {
    let mut out = Vec::new();
    for (id, pick) in &scene.picks {
        if out.len() >= LIMIT {
            break;
        }
        if !kinds.contains(&pick.kind) || pick.name.is_empty() {
            continue;
        }
        let candidates = scene
            .layers
            .iter()
            .filter(|l| l.info.visible)
            .flat_map(|l| l.groups.iter())
            .flat_map(|g| g.items.iter())
            .filter(|item| item.pick == Some(*id))
            .flat_map(|item| candidates(&item.shape));
        for at in candidates {
            if pick_for(scene, at, tolerance, pick.kind).as_ref() == Some(pick) {
                out.push(Anchor {
                    kind: pick.kind,
                    name: pick.name.clone(),
                    at,
                });
                break;
            }
        }
    }
    out
}

/// The ends a wire click takes, in this order: pins and ports, else a net (a wire).
pub const CONNECT_KINDS: [&[PickKind]; 2] = [&[PickKind::Pin, PickKind::Port], &[PickKind::Net]];

/// What a click at `at` picks: for the wire tool's kinds (pins, ports) what [`connect_pick`] takes,
/// else the topmost pick.
fn pick_for(scene: &SceneSnapshot, at: Point2, tolerance: Nm, kind: PickKind) -> Option<Pick> {
    if matches!(kind, PickKind::Pin | PickKind::Port) {
        connect_pick(scene, at, tolerance, Shown::default())
    } else {
        zap_client::view::pick_at(scene, at, tolerance, Default::default())
    }
}

/// The end a click of the wire tool at `at` takes: a pin or port under anything else, else a net. Of two pins in reach
/// the nearer one: the leads of a part can lie closer to each other than `tolerance` reaches.
pub fn connect_pick(scene: &SceneSnapshot, at: Point2, tolerance: Nm, shown: Shown<'_>) -> Option<Pick> {
    CONNECT_KINDS
        .iter()
        .find_map(|kinds| zap_client::view::nearest_kind_at(scene, at, tolerance, kinds, shown))
}
/// Points on or in a shape, the most central first.
fn candidates(shape: &Shape) -> Vec<Point2> {
    let mid = |a: Point2, b: Point2| Point2 {
        x: Nm((a.x.0 + b.x.0) / 2),
        y: Nm((a.y.0 + b.y.0) / 2),
    };
    match shape {
        Shape::Circle(c) => vec![
            c.center,
            Point2 {
                x: Nm(c.center.x.0 + c.radius.0),
                y: c.center.y,
            },
        ],
        Shape::Arc(a) => vec![Point2 {
            x: Nm(a.center.x.0 + a.radius.0),
            y: a.center.y,
        }],
        Shape::Polyline(line) => {
            let mut points: Vec<Point2> = line.points.windows(2).map(|w| mid(w[0], w[1])).collect();
            points.extend(line.points.iter().copied());
            points
        }
        Shape::Polygon(polygon) => {
            let n = polygon.outer.len().max(1) as i64;
            let (sx, sy) = polygon
                .outer
                .iter()
                .fold((0i64, 0i64), |(x, y), p| (x + p.x.0, y + p.y.0));
            let mut points = vec![Point2 {
                x: Nm(sx / n),
                y: Nm(sy / n),
            }];
            points.extend(polygon.outer.iter().copied());
            points
        }
        Shape::Text(t) => vec![t.anchor],
    }
}

/// What the edit in hand would break, as a JSON object.
pub fn broken_json(broken: &Broken) -> String {
    let codes: Vec<String> = broken.markers.iter().map(|m| json_string(&m.code)).collect();
    let refused = broken.refused.as_deref().map_or("null".to_owned(), json_string);
    format!(
        "{{\"broken\":{{\"markers\":[{}],\"refused\":{refused}}}}}",
        codes.join(",")
    )
}

/// The copper the keyboard took the crosshair to, as a JSON object.
pub fn stop_json(pick: &Pick, at: Point2) -> String {
    let (name, x, y) = (json_string(&pick.name), at.x.0, at.y.0);
    format!(
        "{{\"stop\":{{\"kind\":\"{}\",\"name\":{name},\"wx\":{x},\"wy\":{y}}}}}",
        kind_name(pick.kind)
    )
}

fn kind_name(kind: PickKind) -> &'static str {
    match kind {
        PickKind::Instance => "instance",
        PickKind::Pin => "pin",
        PickKind::Pad => "pad",
        PickKind::Port => "port",
        PickKind::Net => "net",
        PickKind::Bus => "bus",
        PickKind::Board => "board",
        PickKind::Affinity => "affinity",
    }
}
/// One frame as a JSON object. `screen` maps a world point to window pixels (CSS pixels in the browser).
pub fn frame_json(
    view: &str,
    revision: u64,
    draws: u64,
    counts: &Counts,
    anchors: &[Anchor],
    screen: impl Fn(Point2) -> (f32, f32),
) -> String {
    let mut out = format!(
        "{{\"view\":{},\"revision\":{revision},\"draws\":{draws},\"errors\":{},\"warnings\":{},\"anchors\":[",
        json_string(view),
        counts.errors,
        counts.warnings
    );
    for (i, a) in anchors.iter().enumerate() {
        let (x, y) = screen(a.at);
        let kind = kind_name(a.kind);
        if i > 0 {
            out.push(',');
        }
        let _ = write!(
            out,
            "{{\"kind\":\"{kind}\",\"name\":{},\"x\":{x:.1},\"y\":{y:.1},\"wx\":{},\"wy\":{}}}",
            json_string(&a.name),
            a.at.x.0,
            a.at.y.0
        );
    }
    out.push_str("]}");
    out
}

/// One edit-to-screen sample as a JSON object.
pub fn sample_json(sample: &super::latency::Sample) -> String {
    format!(
        "{{\"what\":{},\"revision\":{},\"total_ms\":{:.2},\"reply_ms\":{:.2},\"frame_ms\":{:.2}}}",
        json_string(&sample.what),
        sample.revision,
        sample.total_ms,
        sample.reply_ms,
        sample.total_ms - sample.reply_ms
    )
}

pub fn json_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
