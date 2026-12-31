//! The reference texts of the corpus stages `netlist`, `placements` and `layout`.

use std::collections::BTreeMap;

use zap_model::{Path, Placed};

use super::DerivedNet;

/// The netlist reference format: `name: pin, pin` per net, lines in path order of the names.
pub fn netlist_text(nets: &[DerivedNet]) -> String {
    let mut out = String::new();
    for net in nets {
        out.push_str(&net.name.to_string());
        out.push(':');
        for (i, pin) in net.pins.iter().enumerate() {
            out.push_str(if i == 0 { " " } else { ", " });
            out.push_str(&pin.to_string());
        }
        out.push('\n');
    }
    out
}

/// `v / scale` as a decimal with `unit`, trailing zeros dropped: `12_500_000` nm is `12.5mm`.
fn decimal_text(v: i64, scale: u64, digits: usize, unit: &str) -> String {
    let a = v.unsigned_abs();
    let (int, frac) = (a / scale, a % scale);
    let sign = if v < 0 { "-" } else { "" };
    if frac == 0 {
        format!("{sign}{int}{unit}")
    } else {
        let f = format!("{frac:0digits$}");
        format!("{sign}{int}.{}{unit}", f.trim_end_matches('0'))
    }
}

/// Placements as reference text: one line per instance in path order,
/// `path: (x, y) rot a [bottom] [locked]`, lengths in mm and angles in degrees (the corpus stage
/// `placements`).
pub fn placements_text(placements: &BTreeMap<Path, Placed>) -> String {
    let mut out = String::new();
    for (path, placed) in placements {
        out.push_str(&format!(
            "{path}: ({}, {}) rot {}",
            decimal_text(placed.position.x.0, 1_000_000, 6, "mm"),
            decimal_text(placed.position.y.0, 1_000_000, 6, "mm"),
            decimal_text(placed.rotation.0, 1_000_000, 6, "deg"),
        ));
        if placed.bottom {
            out.push_str(" bottom");
        }
        if placed.locked {
            out.push_str(" locked");
        }
        out.push('\n');
    }
    out
}

fn anchor_text(anchor: &zap_model::PlaceAnchor) -> String {
    match anchor {
        zap_model::PlaceAnchor::Origin(p) => format!("{p}.origin"),
        zap_model::PlaceAnchor::Center(p) => p.to_string(),
        zap_model::PlaceAnchor::Pin { pin, .. } => pin.to_string(),
        zap_model::PlaceAnchor::Offset { .. }
        | zap_model::PlaceAnchor::Pad { .. }
        | zap_model::PlaceAnchor::Item { .. } => zap_geom::board::relation::anchor_text(anchor),
    }
}

fn mm_text(v: zap_base::num::Nm) -> String {
    decimal_text(v.0, 1_000_000, 6, "mm")
}

/// Layout statements as reference text (the corpus stage `layout`): one line per placement constraint in
/// elaboration order (`near c1: u1.vdd within 2mm`, `dist(a, b) <= 2mm`, `align_y(a, b)`, `pattern [a,
/// b] step (3mm, 0mm)`), then one line per pose in path order (`pose c1: rot 90deg [bottom] [locked]`),
/// then the outline (`outline fit + 2mm radius 1mm`, `outline rect 60mm x 40mm at (30mm, 20mm) radius
/// 2mm`, `outline polygon (x, y), ..`), then one line per zone in statement order (`zone gnd on bottom
/// outline clearance 0.3mm thermal(spoke: 0.3mm, gap: 0.25mm) priority 0 [keep islands]`), then one line
/// per track and per bundle in statement order (`track t on top width 0.3mm: r1.b -> n1 (5mm, 2mm) ~> r2.a`, `bundle usb [usb_dp, usb_dn] spacing
/// 0.2mm`).
pub fn layout_text(layout: &zap_model::BoardLayout) -> String {
    use zap_model::{LayoutRule, LengthBound, OutlineSpec, PlaceAxis, ZoneConnect, ZoneLayer, ZoneShape};
    let bound = |b: &LengthBound| match b {
        LengthBound::Equal(v) => format!("= {}", mm_text(*v)),
        LengthBound::AtMost(v) => format!("<= {}", mm_text(*v)),
        LengthBound::AtLeast(v) => format!(">= {}", mm_text(*v)),
    };
    let point = |p: &zap_base::num::Point2| format!("({}, {})", mm_text(p.x), mm_text(p.y));
    let mut out = String::new();
    for c in &layout.constraints {
        let line = match &c.rule {
            LayoutRule::Dist { a, b, axis, bound: v } => {
                let f = match axis {
                    None => "dist",
                    Some(PlaceAxis::X) => "dist_x",
                    Some(PlaceAxis::Y) => "dist_y",
                };
                format!("{f}({}, {}) {}", anchor_text(a), anchor_text(b), bound(v))
            }
            LayoutRule::Align { axis, anchors } => {
                let f = if *axis == PlaceAxis::X {
                    "align_x"
                } else {
                    "align_y"
                };
                let names: Vec<String> = anchors.iter().map(anchor_text).collect();
                format!("{f}({})", names.join(", "))
            }
            LayoutRule::Pattern { parts, step } => {
                let names: Vec<String> = parts.iter().map(ToString::to_string).collect();
                format!(
                    "pattern [{}] step ({}, {})",
                    names.join(", "),
                    mm_text(step.0),
                    mm_text(step.1)
                )
            }
            rule => zap_geom::board::relation::rule_text(rule),
        };
        out.push_str(&line);
        out.push('\n');
    }
    for (path, pose) in &layout.poses {
        out.push_str(&format!(
            "pose {path}: rot {}",
            decimal_text(pose.rotation.0, 1_000_000, 6, "deg")
        ));
        if pose.bottom {
            out.push_str(" bottom");
        }
        if pose.locked {
            out.push_str(" locked");
        }
        out.push('\n');
    }
    if let Some((spec, _)) = &layout.outline {
        let line = match spec {
            OutlineSpec::Fit { margin, radius, .. } => {
                format!("outline fit + {} radius {}", mm_text(*margin), mm_text(*radius))
            }
            OutlineSpec::Rect {
                center,
                width,
                height,
                radius,
            } => format!(
                "outline rect {} x {} at {} radius {}",
                mm_text(*width),
                mm_text(*height),
                point(center),
                mm_text(*radius)
            ),
            OutlineSpec::Area { outer, holes } => {
                format!("area of {} corners with {} cutouts", outer.len(), holes.len())
            }
            OutlineSpec::Polygon(points) => {
                let points: Vec<String> = points.iter().map(point).collect();
                format!("outline polygon {}", points.join(", "))
            }
        };
        out.push_str(&line);
        out.push('\n');
    }
    for zone in &layout.zones {
        let side = match &zone.layer {
            ZoneLayer::Top => "top",
            ZoneLayer::Bottom => "bottom",
            ZoneLayer::Inner(n) => &format!("inner({n})"),
            ZoneLayer::Named(name) => name.as_str(),
        };
        let shape = match &zone.shape {
            ZoneShape::Outline => "outline".to_owned(),
            ZoneShape::Rect {
                center,
                width,
                height,
            } => format!(
                "rect {} x {} at {}",
                mm_text(*width),
                mm_text(*height),
                point(center)
            ),
            ZoneShape::Contours(contours) => format!("area of {} contours", contours.len()),
            ZoneShape::Around { parts, margin } => {
                let parts: Vec<String> = parts.iter().map(ToString::to_string).collect();
                let margin = margin.map_or(String::new(), |m| format!(" margin {}", mm_text(m)));
                format!("around {}{margin}", parts.join(", "))
            }
            ZoneShape::Polygon(points) => {
                let points: Vec<String> = points.iter().map(point).collect();
                format!("polygon {}", points.join(", "))
            }
        };
        let connect = match zone.connect {
            ZoneConnect::Thermal { spoke, gap } => {
                format!("thermal(spoke: {}, gap: {})", mm_text(spoke), mm_text(gap))
            }
            ZoneConnect::Solid => "solid".to_owned(),
        };
        out.push_str(&format!(
            "zone {} on {side} {shape} clearance {} {connect} priority {}{}\n",
            zone.net,
            mm_text(zone.clearance),
            zone.priority,
            if zone.keep_islands { " keep islands" } else { "" }
        ));
    }
    for track in &layout.tracks {
        out.push_str(&track_text(track));
        out.push('\n');
    }
    for route in &layout.autoroutes {
        let target = route.net.as_ref().map_or("all".to_owned(), ToString::to_string);
        out.push_str(&format!("route {target} auto"));
        if let Some(w) = route.width {
            out.push_str(&format!(" width {}", mm_text(w)));
        }
        if let Some(c) = route.clearance {
            out.push_str(&format!(" clearance {}", mm_text(c)));
        }
        out.push('\n');
    }
    for bundle in &layout.bundles {
        let members: Vec<String> = bundle.members.iter().map(ToString::to_string).collect();
        out.push_str(&format!(
            "bundle {} [{}] spacing {}\n",
            bundle.path,
            members.join(", "),
            mm_text(bundle.spacing)
        ));
    }
    out
}

/// One track as reference text: `track t on top width 0.3mm: r1.b -> n1 (5mm, 2mm) grid 1mm ~> r2.a`, where
/// `->` is a straight manual span, `-[(x, y), ..]->` a manual span through vertices and `~>` an auto span.
fn track_text(track: &zap_model::TrackSpec) -> String {
    use zap_model::{NodePos, SpanMode, TrackLayer};
    let point = |p: &zap_base::num::Point2| format!("({}, {})", mm_text(p.x), mm_text(p.y));
    let layer = |l: &TrackLayer| match l {
        TrackLayer::Top => "top".to_owned(),
        TrackLayer::Bottom => "bottom".to_owned(),
        TrackLayer::Inner(n) => format!("inner({n})"),
        TrackLayer::Named(n) => n.clone(),
    };
    let mut out = format!("track {} on {}", track.path, layer(&track.layer));
    if let Some(w) = track.width {
        out.push_str(&format!(" width {}", mm_text(w)));
    }
    if let Some(c) = track.clearance {
        out.push_str(&format!(" clearance {}", mm_text(c)));
    }
    out.push(':');
    for (k, node) in track.nodes.iter().enumerate() {
        if let Some(span) = k.checked_sub(1).and_then(|s| track.spans.get(s)) {
            let arrow = match &span.mode {
                SpanMode::Auto => " ~>".to_owned(),
                SpanMode::Manual(v) if v.is_empty() => " ->".to_owned(),
                SpanMode::Manual(v) => {
                    let v: Vec<String> = v.iter().map(point).collect();
                    format!(" -[{}]->", v.join(", "))
                }
            };
            out.push_str(&arrow);
            if let Some(w) = span.width {
                out.push_str(&format!(" width {}", mm_text(w)));
            }
        }
        let pos = match &node.pos {
            NodePos::Pad { pin, .. } => pin.to_string(),
            NodePos::Fixed(p) => format!("{} {}", node.name, point(p)),
            NodePos::Relative { anchor, offset } => format!(
                "{} ({}, {}) from {}",
                node.name,
                mm_text(offset.x),
                mm_text(offset.y),
                anchor_text(anchor)
            ),
            NodePos::Junction { track, node } => format!("{track}.{node}"),
            NodePos::Free => format!("{} free", node.name),
        };
        out.push(' ');
        out.push_str(&pos);
        if let Some(g) = node.grid {
            out.push_str(&format!(" grid {}", mm_text(g)));
        }
        if let Some(a) = node.angle {
            out.push_str(&format!(" angle {}", decimal_text(a.0, 1_000_000, 6, "deg")));
        }
        if let Some(w) = node.width {
            out.push_str(&format!(" width {}", mm_text(w)));
        }
        if let Some(to) = &node.via {
            out.push_str(&format!(" via to {}", layer(to)));
        }
        if let Some((size, drill)) = node.via_size {
            out.push_str(&format!(" size {} drill {}", mm_text(size), mm_text(drill)));
        }
    }
    out
}
