use super::*;

#[test]
fn quarter_arc_stays_on_the_circle() {
    let pts = arc(
        Pt { x: 1_000_000, y: 0 },
        Pt {
            x: 707_107,
            y: 707_107,
        },
        Pt { x: 0, y: 1_000_000 },
        1_000,
    );
    assert_eq!(pts.last(), Some(&Pt { x: 0, y: 1_000_000 }));
    assert!(pts.len() > 4);
    for p in &pts {
        let r = ((p.x as f64).powi(2) + (p.y as f64).powi(2)).sqrt();
        assert!((r - 1_000_000.0).abs() < 2.0, "{p:?}");
        assert!(p.x >= 0 && p.y >= 0);
    }
}

#[test]
fn arc_goes_the_way_of_its_middle() {
    let pts = arc(
        Pt { x: 1_000_000, y: 0 },
        Pt { x: 0, y: -1_000_000 },
        Pt { x: -1_000_000, y: 0 },
        1_000,
    );
    assert!(pts.iter().all(|p| p.y <= 0));
}

#[test]
fn an_arc_back_to_its_start_is_a_circle() {
    let start = Pt { x: 1_000_000, y: 0 };
    let pts = arc(start, Pt { x: -1_000_000, y: 0 }, start, 1_000);
    assert_eq!(pts.last(), Some(&start));
    for (x, y) in [(true, true), (true, false), (false, true), (false, false)] {
        assert!(pts.iter().any(|p| (p.x > 100_000) == x && (p.y > 100_000) == y));
    }
}

#[test]
fn circle_closes() {
    let pts = circle(Pt { x: 0, y: 0 }, Pt { x: 500_000, y: 0 }, 1_000);
    assert_eq!(pts[0], Pt { x: 500_000, y: 0 });
    assert!(pts.len() > 8);
    assert!(pts.iter().any(|p| p.x < -400_000));
}
