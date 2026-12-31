use zap_base::num::{Angle, Nm, Point2, Vec2};

use crate::sketch::entity::{
    Arc, BBox, Circle, Ellipse, Entity, Point, Polygon, Rect, RoundRect, Segment, Slot,
};
use crate::sketch::frame::Frame;

fn p(x: i64, y: i64) -> Point2 {
    Point2 { x: Nm(x), y: Nm(y) }
}

fn deg(d: i64) -> Angle {
    Angle(d * 1_000_000)
}

fn rect(w: i64, h: i64, rot: i64) -> Rect {
    Rect {
        center: p(0, 0),
        width: Nm(w),
        height: Nm(h),
        rotation: deg(rot),
        mirrored: false,
    }
}

#[test]
fn rect_corners_run_counterclockwise_from_lower_left() {
    let r = rect(10, 4, 0);
    assert_eq!(r.corners().unwrap(), [p(-5, -2), p(5, -2), p(5, 2), p(-5, 2)]);
    assert_eq!(r.edge(2).unwrap(), Segment::new(p(5, 2), p(-5, 2)));
    assert!(r.corner(4).is_err());
}

#[test]
fn rotated_rect_corners_are_exact_on_quarter_turns() {
    let r = rect(10, 4, 90);
    assert_eq!(r.corner(0).unwrap(), p(2, -5));
    assert_eq!(r.corner(2).unwrap(), p(-2, 5));
}

#[test]
fn odd_sizes_round_half_away_from_zero() {
    let r = rect(3, 2, 0);
    assert_eq!(r.corner(0).unwrap(), p(-2, -1));
    assert_eq!(r.corner(1).unwrap(), p(2, -1));
}

#[test]
fn bounding_boxes() {
    let c = Entity::Circle(Circle {
        center: p(1, 1),
        radius: Nm(3),
    });
    assert_eq!(
        c.bbox().unwrap(),
        BBox {
            min: p(-2, -2),
            max: p(4, 4)
        }
    );
    let quarter = Entity::Arc(Arc {
        center: p(0, 0),
        radius: Nm(10),
        start: deg(0),
        sweep: deg(90),
    });
    assert_eq!(
        quarter.bbox().unwrap(),
        BBox {
            min: p(0, 0),
            max: p(10, 10)
        }
    );
    let e = Entity::Ellipse(Ellipse {
        center: p(0, 0),
        rx: Nm(6),
        ry: Nm(2),
        rotation: deg(90),
    });
    assert_eq!(
        e.bbox().unwrap(),
        BBox {
            min: p(-2, -6),
            max: p(2, 6)
        }
    );
    let rr = Entity::RoundRect(RoundRect {
        rect: rect(10, 4, 0),
        radius: Nm(1),
    });
    assert_eq!(
        rr.bbox().unwrap(),
        BBox {
            min: p(-5, -2),
            max: p(5, 2)
        }
    );
    let s = Entity::Slot(Slot {
        center: p(0, 0),
        length: Nm(10),
        width: Nm(4),
        rotation: deg(90),
    });
    assert_eq!(
        s.bbox().unwrap(),
        BBox {
            min: p(-2, -5),
            max: p(2, 5)
        }
    );
}

#[test]
fn centroid_removes_holes_whatever_their_orientation() {
    let outer = vec![p(0, 0), p(12, 0), p(12, 12), p(0, 12)];
    let hole = vec![p(8, 8), p(10, 8), p(10, 10), p(8, 10)];
    let mut reversed = hole.clone();
    reversed.reverse();
    let a = Polygon {
        outer: outer.clone(),
        holes: vec![hole],
    };
    let b = Polygon {
        outer,
        holes: vec![reversed],
    };
    // (144 · 6 − 4 · 9) / 140 = 5.91 on both axes.
    assert_eq!(a.centroid().unwrap(), p(6, 6));
    assert_eq!(a.centroid(), b.centroid());
    assert!(Polygon::new(vec![p(0, 0), p(1, 1), p(2, 2)]).centroid().is_err());
}

#[test]
fn problems_are_reported() {
    assert!(Entity::Point(Point { at: p(0, 0) }).problems().is_empty());
    assert!(
        !Entity::Circle(Circle {
            center: p(0, 0),
            radius: Nm(0)
        })
        .problems()
        .is_empty()
    );
    let too_round = Entity::RoundRect(RoundRect {
        rect: rect(10, 4, 0),
        radius: Nm(3),
    });
    assert_eq!(
        too_round.problems(),
        vec!["the corner radius exceeds half the shorter side"]
    );
    let short = Entity::Slot(Slot {
        center: p(0, 0),
        length: Nm(3),
        width: Nm(4),
        rotation: deg(0),
    });
    assert_eq!(short.problems().len(), 1);
    let bad_arc = Entity::Arc(Arc {
        center: p(0, 0),
        radius: Nm(1),
        start: deg(0),
        sweep: deg(400),
    });
    assert_eq!(bad_arc.problems().len(), 1);
}

#[test]
fn degrees_of_freedom_per_entity() {
    assert_eq!(Entity::Point(Point { at: p(0, 0) }).dof(), 2);
    assert_eq!(Entity::Segment(Segment::new(p(0, 0), p(1, 0))).dof(), 4);
    assert_eq!(Entity::Rect(rect(1, 1, 0)).dof(), 5);
    let g = Polygon {
        outer: vec![p(0, 0), p(4, 0), p(0, 4)],
        holes: vec![vec![p(1, 1), p(2, 1), p(1, 2)]],
    };
    assert_eq!(Entity::Polygon(g).dof(), 12);
}

#[test]
fn mirroring_keeps_arcs_counterclockwise() {
    let a = Entity::Arc(Arc {
        center: p(0, 0),
        radius: Nm(5),
        start: deg(0),
        sweep: deg(90),
    });
    let m = a.transformed(&Frame::mirrored()).unwrap();
    // The first quadrant mirrors onto the second.
    assert_eq!(
        m,
        Entity::Arc(Arc {
            center: p(0, 0),
            radius: Nm(5),
            start: deg(90),
            sweep: deg(90)
        })
    );
}

#[test]
fn transforming_a_rect_keeps_its_size_exact() {
    let f = Frame::new(Vec2 { x: Nm(100), y: Nm(0) }, deg(30), false);
    let Entity::Rect(r) = Entity::Rect(rect(10, 4, 15)).transformed(&f).unwrap() else {
        panic!("not a rect")
    };
    assert_eq!((r.width, r.height, r.rotation), (Nm(10), Nm(4), deg(45)));
    assert_eq!(r.center, p(100, 0));
}

#[test]
fn outline_pieces() {
    let rr = Entity::RoundRect(RoundRect {
        rect: rect(10, 4, 0),
        radius: Nm(1),
    });
    assert_eq!(rr.pieces().unwrap().len(), 8);
    let sharp = Entity::RoundRect(RoundRect {
        rect: rect(10, 4, 0),
        radius: Nm(0),
    });
    assert_eq!(sharp.pieces().unwrap().len(), 4);
    let s = Entity::Slot(Slot {
        center: p(0, 0),
        length: Nm(10),
        width: Nm(4),
        rotation: deg(0),
    });
    assert_eq!(s.pieces().unwrap().len(), 4);
    assert!(
        Entity::Ellipse(Ellipse {
            center: p(0, 0),
            rx: Nm(1),
            ry: Nm(1),
            rotation: deg(0)
        })
        .pieces()
        .is_err()
    );
}

#[test]
fn arc_angles() {
    let a = Arc {
        center: p(0, 0),
        radius: Nm(1),
        start: deg(350),
        sweep: deg(20),
    };
    assert_eq!(a.end_angle(), deg(10));
    assert_eq!(a.mid_angle(), Some(deg(0)));
    assert!(a.contains_angle(deg(5)));
    assert!(!a.contains_angle(deg(180)));
}

mod mirrored {
    use super::*;
    use crate::sketch::entity::TextBox;
    use crate::sketch::value::{AnchorValue, Dir};

    fn close(a: Point2, b: Point2, tol: i64) -> bool {
        (a.x.0 - b.x.0).abs() <= tol && (a.y.0 - b.y.0).abs() <= tol
    }

    fn same_dir(a: Dir, b: Dir, tol_udeg: i64) -> bool {
        let d = Angle(a.to_angle().0 - b.to_angle().0).normalized().0;
        d.min(360_000_000 - d) <= tol_udeg
    }

    /// The anchor of the image against the image of the anchor.
    fn commutes(e: &Entity, f: &Frame, tol: i64, tol_udeg: i64) {
        let image = e.transformed(f).unwrap();
        for role in e.roles() {
            let name = role.to_string();
            // Bounding boxes are named in the parent frame, and an edge normal is left of the edge,
            // which a mirror turns to the right: neither follows the shape.
            if name.contains("bbox") || name.contains("normal") {
                continue;
            }
            let (Ok(before), Ok(after)) = (e.anchor(&role), image.anchor(&role)) else {
                continue;
            };
            let ok = match (before, after) {
                (AnchorValue::Point(a), AnchorValue::Point(b)) => close(f.apply_point(a).unwrap(), b, tol),
                (AnchorValue::Dir(a), AnchorValue::Dir(b)) => same_dir(f.apply_dir(a), b, tol_udeg),
                (AnchorValue::Line(a), AnchorValue::Line(b)) => {
                    let a = f.apply_line(a).unwrap();
                    close(a.through, b.through, tol) && same_dir(a.dir, b.dir, tol_udeg)
                }
                (AnchorValue::Segment(a), AnchorValue::Segment(b)) => {
                    close(f.apply_point(a.start).unwrap(), b.start, tol)
                        && close(f.apply_point(a.end).unwrap(), b.end, tol)
                }
                _ => false,
            };
            assert!(ok, "{name} of {e:?} under {f:?}");
        }
    }

    fn shapes() -> Vec<Entity> {
        let r = Rect {
            center: p(1_000_000, -2_500_000),
            width: Nm(10_000_000),
            height: Nm(4_000_000),
            rotation: deg(20),
            mirrored: false,
        };
        vec![
            Entity::Rect(r),
            Entity::Rect(Rect { mirrored: true, ..r }),
            Entity::RoundRect(RoundRect {
                rect: r,
                radius: Nm(500_000),
            }),
            Entity::TextBox(TextBox {
                rect: r,
                text: "U1".into(),
            }),
        ]
    }

    #[test]
    fn anchors_of_rectangles_follow_a_mirroring_frame() {
        let v = Vec2 {
            x: Nm(3_000_000),
            y: Nm(-7_000_000),
        };
        for e in shapes() {
            for quarter in 0..4 {
                // Rotations by multiples of 90° keep the rectangle's own rotation (20°) but add no
                // rounding of their own beyond the shape's.
                commutes(&e, &Frame::new(v, deg(90 * quarter), true), 2, 100);
            }
            commutes(&e, &Frame::new(v, deg(30), true), 2, 100);
            commutes(&e, &Frame::new(v, deg(30), false), 2, 100);
        }
    }

    #[test]
    fn a_rectangle_on_the_bottom_keeps_its_corner_names_exactly() {
        let r = Rect::new(p(0, 0), Nm(10), Nm(4));
        let flipped = Entity::Rect(r).transformed(&Frame::mirrored()).unwrap();
        let Entity::Rect(m) = flipped else {
            panic!("{flipped:?}")
        };
        assert!(m.mirrored);
        // ne of the original is (5, 2); its mirror image is (−5, 2).
        assert_eq!(m.corner(2), Ok(p(-5, 2)));
        assert_eq!(m.edge(2).map(|s| (s.start, s.end)), Ok((p(-5, 2), p(5, 2))));
        assert_eq!(m.axis_y(), Dir::NORTH);
        // Mirroring again restores the original.
        let back = Entity::Rect(m).transformed(&Frame::mirrored()).unwrap();
        assert_eq!(back, Entity::Rect(r));
    }

    #[test]
    fn corner_arcs_of_a_mirrored_rounded_rectangle_are_images_of_the_originals() {
        let rr = RoundRect {
            rect: Rect::new(p(0, 0), Nm(10), Nm(6)),
            radius: Nm(2),
        };
        let Entity::RoundRect(m) = Entity::RoundRect(rr).transformed(&Frame::mirrored()).unwrap() else {
            panic!()
        };
        for i in 0..4 {
            let (a, b) = (rr.corner_arc(i).unwrap(), m.corner_arc(i).unwrap());
            let mirrored = Entity::Arc(a).transformed(&Frame::mirrored()).unwrap();
            assert_eq!(mirrored, Entity::Arc(b), "corner {i}");
        }
    }
}
