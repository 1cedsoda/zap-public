use crate::{Arc, Cap, Circle, Fill, Item, Layer, LayerRole, PickId, Polygon, Polyline, Style, Text};
use zap_base::color::Rgba;
use zap_base::num::{Angle, Nm, Point2};

use super::{
    Atlas, End, FLAT_VERTEX_SIZE, FlatGeometry, FlatVertex, Kind, SPARE, TessCache, arc_points,
    tessellate_layer, tessellate_layer_cached,
};

const MM: i64 = 1_000_000;
const TOLERANCE: f32 = 0.001;

fn p(x_mm: i64, y_mm: i64) -> Point2 {
    Point2 {
        x: Nm(x_mm * MM),
        y: Nm(y_mm * MM),
    }
}

fn layer(items: Vec<Item>) -> Layer {
    let mut layer = Layer::new("test", LayerRole::Copper, Rgba::opaque(255, 0, 0), 0);
    layer.items = items.into();
    layer
}

fn no_picks(_: PickId) -> u32 {
    0
}

fn tessellate(items: Vec<Item>) -> FlatGeometry {
    let geometry = tessellate_layer(&layer(items), TOLERANCE, &no_picks);
    assert!(geometry.skipped.is_empty(), "skipped {:?}", geometry.skipped);
    geometry
}

/// Sum of the triangle areas in mm², which equals the covered area when triangles do not overlap.
fn area(geometry: &FlatGeometry) -> f64 {
    geometry
        .indices
        .chunks(3)
        .map(|t| {
            let [a, b, c] = [t[0], t[1], t[2]].map(|i| geometry.vertices[i as usize].position);
            let cross = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
            f64::from(cross.abs()) / 2.0
        })
        .sum()
}

fn close(actual: f64, expected: f64, tolerance: f64) -> bool {
    (actual - expected).abs() <= tolerance
}

/// The cache keeps the triangles of every item: with room to spare in each, a large board did not fit into a browser.
#[test]
fn kept_triangles_take_no_more_than_their_size() {
    let line = Item::new(Polyline {
        points: vec![p(0, 0), p(5, 0)],
        width: Nm(MM),
        cap: Cap::Round,
        closed: false,
    });
    let square = Item::new(Polygon {
        outer: vec![p(0, 0), p(5, 0), p(5, 5), p(0, 5)].into(),
        holes: Vec::new(),
    });
    let mut cache = TessCache::default();
    let layer = layer(vec![line, square]);
    let mut atlas = Atlas::default();
    tessellate_layer_cached(
        layer.items.iter(),
        layer.color,
        TOLERANCE,
        &no_picks,
        &mut cache,
        &mut atlas,
    );
    let kept = cache.items.values().flatten().flat_map(|c| &c.geometry);
    let room: Vec<_> = kept
        .map(|(v, i)| (v.capacity() - v.len(), i.capacity() - i.len()))
        .collect();
    assert_eq!(room, [(0, 0), (0, 0)]);
}
#[test]
fn square_polygon_is_two_triangles_of_its_area() {
    let geometry = tessellate(vec![Item::new(Polygon {
        outer: vec![p(0, 0), p(10, 0), p(10, 10), p(0, 10)].into(),
        holes: vec![],
    })]);
    assert_eq!(geometry.indices.len(), 6);
    assert!(close(area(&geometry), 100.0, 1e-3), "area {}", area(&geometry));
}

#[test]
fn holes_are_cut_out_whatever_their_winding() {
    for hole in [
        vec![p(2, 2), p(4, 2), p(4, 4), p(2, 4)],
        vec![p(2, 2), p(2, 4), p(4, 4), p(4, 2)],
    ] {
        let geometry = tessellate(vec![Item::new(Polygon {
            outer: vec![p(0, 0), p(10, 0), p(10, 10), p(0, 10)].into(),
            holes: vec![hole.into()],
        })]);
        assert!(close(area(&geometry), 96.0, 1e-3), "area {}", area(&geometry));
    }
}

#[test]
fn straight_butt_stroke_covers_length_times_width() {
    let segments = segments(vec![Item::new(Polyline {
        points: vec![p(0, 0), p(10, 0)],
        width: Nm(MM),
        cap: Cap::Butt,
        closed: false,
    })]);
    assert_eq!(segments.len(), 1);
    assert_eq!(segments[0].segment, [0.0, 0.0, 10.0, 0.0]);
    assert_eq!(segments[0].size, [0.5, 0.0]);
    assert_eq!(segments[0].kind, Kind::Stroke(End::Butt, End::Butt));
}

/// The first vertex of every segment's quad.
fn segments(items: Vec<Item>) -> Vec<FlatVertex> {
    let geometry = tessellate(items);
    assert_eq!(geometry.indices.len(), geometry.vertices.len() / 4 * 6);
    geometry.vertices.chunks(4).map(|quad| quad[0]).collect()
}

#[test]
fn joints_know_their_neighbours_and_ends_their_cap() {
    let line = |closed: bool| {
        segments(vec![Item::new(Polyline {
            // The doubled point is one point.
            points: vec![p(0, 0), p(4, 0), p(4, 0), p(4, 3)],
            width: Nm(MM),
            cap: Cap::Square,
            closed,
        })])
    };
    let open = line(false);
    assert_eq!(open.len(), 2);
    assert_eq!(open[0].kind, Kind::Stroke(End::Square, End::Joint));
    assert_eq!(open[0].around, [0.0, 0.0, 4.0, 3.0]);
    assert_eq!(open[1].kind, Kind::Stroke(End::Joint, End::Square));
    assert_eq!(open[1].around, [0.0, 0.0, 4.0, 3.0]);
    let closed = line(true);
    assert_eq!(closed.len(), 3);
    assert!(
        closed
            .iter()
            .all(|s| s.kind == Kind::Stroke(End::Joint, End::Joint))
    );
    assert_eq!(closed[2].segment, [4.0, 3.0, 0.0, 0.0]);
    assert_eq!(closed[2].around, [4.0, 0.0, 4.0, 0.0]);
}

#[test]
fn a_disc_is_a_dot_of_its_radius() {
    let segments = segments(vec![Item::new(Circle {
        center: p(5, 5),
        radius: Nm(2 * MM),
    })]);
    assert_eq!(segments.len(), 1);
    assert_eq!(segments[0].segment, [0.0; 4]);
    assert_eq!(segments[0].size, [2.0, 0.0]);
    assert_eq!(segments[0].kind, Kind::Stroke(End::Round, End::Round));
}

#[test]
fn outlined_circle_is_a_ring() {
    let ring = segments(vec![
        Item::new(Circle {
            center: p(0, 0),
            radius: Nm(2 * MM),
        })
        .with_style(Style {
            color: None,
            fill: Fill::Outline { width: Nm(MM) },
            fade_to: None,
            dash: None,
            hatch: None,
            cutout: None,
        }),
    ]);
    assert!(ring.len() > 20);
    for (i, s) in ring.iter().enumerate() {
        let [ax, ay, bx, by] = s.segment.map(f64::from);
        assert!(close(ax.hypot(ay), 2.0, 1e-5) && close(bx.hypot(by), 2.0, 1e-5));
        // Closed: every segment starts where the one before ended.
        let before = ring[(i + ring.len() - 1) % ring.len()].segment;
        assert_eq!([s.segment[0], s.segment[1]], [before[2], before[3]]);
        assert_eq!(s.kind, Kind::Stroke(End::Joint, End::Joint));
    }
}

#[test]
fn degenerate_items_and_blank_text_produce_nothing() {
    let geometry = tessellate(vec![
        Item::new(Polyline {
            points: vec![p(0, 0)],
            width: Nm(MM),
            cap: Cap::Round,
            closed: false,
        }),
        Item::new(Polyline {
            points: vec![p(0, 0), p(1, 1)],
            width: Nm(0),
            cap: Cap::Round,
            closed: false,
        }),
        Item::new(Polygon {
            outer: vec![p(0, 0), p(1, 1)].into(),
            holes: vec![],
        }),
        Item::new(Circle {
            center: p(0, 0),
            radius: Nm(0),
        }),
        Item::new(Arc {
            center: p(0, 0),
            radius: Nm(MM),
            start: Angle::ZERO,
            sweep: Angle::ZERO,
            width: Nm(MM),
            cap: Cap::Round,
        }),
        Item::new(Text {
            anchor: p(0, 0),
            text: " \n ".to_owned(),
            height: Nm(MM),
            rotation: Angle::ZERO,
            h_align: Default::default(),
            v_align: Default::default(),
            mirrored: false,
            italic: false,
        }),
    ]);
    assert!(geometry.vertices.is_empty());
    assert!(geometry.indices.is_empty());
}

#[test]
fn items_keep_their_order_color_and_pick_index() {
    let blue = Rgba::opaque(0, 0, 255);
    let square = |x: i64| Polygon {
        outer: vec![p(x, 0), p(x + 1, 0), p(x + 1, 1), p(x, 1)].into(),
        holes: vec![],
    };
    let items = vec![
        Item::new(square(0)).with_pick(PickId(40)),
        Item::new(square(5)).with_style(Style {
            color: Some(blue),
            fill: Fill::Solid,
            fade_to: None,
            dash: None,
            hatch: None,
            cutout: None,
        }),
    ];
    let picks = |id: PickId| if id == PickId(40) { 7 } else { 99 };
    let geometry = tessellate_layer(&layer(items), TOLERANCE, &picks);
    assert_eq!(geometry.vertices.len(), 8);
    let first = &geometry.vertices[..4];
    let second = &geometry.vertices[4..];
    assert!(first.iter().all(|v| v.pick == 7 && v.absolute_mm()[0] < 2.0));
    assert!(first.iter().all(|v| v.color == Rgba::opaque(255, 0, 0)));
    assert!(second.iter().all(|v| v.pick == 0 && v.absolute_mm()[0] > 4.0));
    assert!(second.iter().all(|v| v.color == blue));
    // Indices of the second item point at its own vertices.
    assert!(geometry.indices[6..].iter().all(|i| *i >= 4));
    assert_eq!(geometry.vertex_bytes().len() as u64, 8 * FLAT_VERTEX_SIZE);
    assert_eq!(geometry.index_bytes().len(), geometry.indices.len() * 4);
}

#[test]
fn arc_points_hit_the_end_points_and_respect_the_tolerance() {
    let points = arc_points(p(0, 0), Nm(10 * MM), Angle(0), Angle::RIGHT, 0.01, p(0, 0));
    let first = points[0];
    let last = points[points.len() - 1];
    assert!((first.x - 10.0).abs() < 1e-5 && first.y.abs() < 1e-5);
    assert!(last.x.abs() < 1e-5 && (last.y - 10.0).abs() < 1e-5);
    // Sagitta of each chord stays within the tolerance.
    for pair in points.windows(2) {
        let mid_x = f64::from(pair[0].x + pair[1].x) / 2.0;
        let mid_y = f64::from(pair[0].y + pair[1].y) / 2.0;
        let sagitta = 10.0 - (mid_x * mid_x + mid_y * mid_y).sqrt();
        assert!(sagitta <= 0.0101, "sagitta {sagitta}");
    }
    let clockwise = arc_points(
        p(0, 0),
        Nm(10 * MM),
        Angle(0),
        Angle(-Angle::RIGHT.0),
        0.01,
        p(0, 0),
    );
    assert!(clockwise[clockwise.len() - 1].y < -9.99);
}

#[test]
fn butt_arc_covers_its_annulus_sector() {
    let arc = segments(vec![Item::new(Arc {
        center: p(0, 0),
        radius: Nm(10 * MM),
        start: Angle(0),
        sweep: Angle(180_000_000),
        width: Nm(2 * MM),
        cap: Cap::Butt,
    })]);
    let length: f32 = arc
        .iter()
        .map(|s| (s.segment[2] - s.segment[0]).hypot(s.segment[3] - s.segment[1]))
        .sum();
    assert!(
        close(f64::from(length), 10.0 * core::f64::consts::PI, 0.01),
        "{length}"
    );
    assert_eq!(arc[0].kind, Kind::Stroke(End::Butt, End::Joint));
    assert_eq!(arc[arc.len() - 1].kind, Kind::Stroke(End::Joint, End::Butt));
}

/// The same items one meter and ten kilometers from the origin: tessellation runs relative to each item,
/// so the relative vertices are bit for bit those near the origin, and only the split origin differs.
#[test]
fn far_from_the_origin_items_tessellate_to_identical_relative_vertices() {
    let items = |dx: i64, dy: i64| {
        let at = |x: i64, y: i64| Point2 {
            x: Nm(x + dx),
            y: Nm(y + dy),
        };
        vec![
            Item::new(Polygon {
                outer: vec![at(0, 0), at(1_234_567, 0), at(1_234_567, 765_433), at(0, 765_433)].into(),
                holes: vec![],
            }),
            Item::new(Polyline {
                points: vec![at(10, 20), at(2_000_001, 3_000_003)],
                width: Nm(150_000),
                cap: Cap::Round,
                closed: false,
            }),
            Item::new(Circle {
                center: at(5_000_000, 5_000_000),
                radius: Nm(400_001),
            }),
        ]
    };
    let near = tessellate(items(0, 0));
    for (dx, dy) in [
        (1_000_000_000, -1_000_000_000),
        (10_000_000_000_000, 7_000_000_000_001),
    ] {
        let far = tessellate(items(dx, dy));
        assert_eq!(far.indices, near.indices);
        assert_eq!(far.vertices.len(), near.vertices.len());
        for (a, b) in near.vertices.iter().zip(&far.vertices) {
            assert_eq!(a.position.map(f32::to_bits), b.position.map(f32::to_bits));
            assert_eq!(a.segment.map(f32::to_bits), b.segment.map(f32::to_bits));
            // The origin moved by exactly the offset, to far below a nanometer.
            let (pa, pb) = (a.absolute_mm(), b.absolute_mm());
            let moved = [pb[0] - pa[0], pb[1] - pa[1]];
            let expected = [dx as f64 / 1e6, dy as f64 / 1e6];
            assert!((moved[0] - expected[0]).abs() < 1e-3 && (moved[1] - expected[1]).abs() < 1e-3);
        }
    }
}

#[test]
fn cached_items_tessellate_to_the_same_bytes() {
    let square = |x: i64| {
        Item::new(Polygon {
            outer: vec![p(x, 0), p(x + 2, 0), p(x + 2, 2), p(x, 2)].into(),
            holes: Vec::new(),
        })
    };
    let line = Item::new(Polyline {
        points: vec![p(0, 0), p(5, 3)],
        width: Nm(200_000),
        cap: Cap::Round,
        closed: false,
    });
    let (mut cache, mut atlas) = (TessCache::default(), Atlas::default());
    let bytes = |g: &FlatGeometry| (g.vertex_bytes(), g.index_bytes(), g.skipped.clone());
    let first = layer(vec![square(0), line.clone(), square(10)]);
    let moved = layer(vec![square(1), line, square(10)]);
    for l in [&first, &moved, &first, &moved] {
        let cold = tessellate_layer(l, TOLERANCE, &no_picks);
        let warm = tessellate_layer_cached(
            l.items.iter(),
            l.color,
            TOLERANCE,
            &no_picks,
            &mut cache,
            &mut atlas,
        );
        assert_eq!(bytes(&cold), bytes(&warm));
        cache.sweep(3);
    }
}

/// A long drag leaves an item behind with every move; the cache stays within what is shown and a little more, and what
/// is still drawn stays in it.
#[test]
fn a_long_drag_does_not_fill_the_cache() {
    let (mut cache, mut atlas) = (TessCache::default(), Atlas::default());
    let square = |x: i64| {
        Item::new(Polygon {
            outer: vec![p(x, 0), p(x + 1, 0), p(x + 1, 1), p(x, 1)].into(),
            holes: vec![],
        })
    };
    let still = square(-5);
    for x in 0..3_000 {
        let shown = layer(vec![still.clone(), square(x)]);
        tessellate_layer_cached(
            shown.items.iter(),
            shown.color,
            TOLERANCE,
            &no_picks,
            &mut cache,
            &mut atlas,
        );
        cache.sweep(2);
        assert!(cache.len <= 4 + SPARE, "{} items", cache.len);
    }
    assert_eq!(cache.len, cache.items.values().map(Vec::len).sum::<usize>());
    let before = cache.len;
    let still = layer(vec![still]);
    tessellate_layer_cached(
        still.items.iter(),
        still.color,
        TOLERANCE,
        &no_picks,
        &mut cache,
        &mut atlas,
    );
    assert_eq!(cache.len, before, "what is drawn was forgotten");
}
