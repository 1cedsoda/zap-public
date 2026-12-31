use zap_base::diag::{Severity, Span};
use zap_base::num::{Nm, Point2};
use zap_geom::poly::Rect;

use crate::drc::{Drc, Violation, codes, mm};

fn violation(severity: Severity, at: Option<Rect>) -> Violation {
    Violation {
        code: codes::CLEARANCE,
        severity,
        message: "pad 1 of `r1` (net `a`) and a track (net `b`) are too close".into(),
        at,
        layer: Some("L1".into()),
        paths: vec![
            zap_model::Path::parse("r1").expect("path"),
            zap_model::Path::parse("r2").expect("path"),
        ],
        nets: vec!["a".into(), "b".into()],
        span: Span::DETACHED,
        labels: Vec::new(),
        hint: None,
        fix: None,
        gap: None,
    }
}

fn rect(x0: i64, y0: i64, x1: i64, y1: i64) -> Rect {
    Rect {
        min: Point2::new(Nm(x0), Nm(y0)),
        max: Point2::new(Nm(x1), Nm(y1)),
    }
}

#[test]
fn lengths_print_in_millimeters() {
    assert_eq!(mm(Nm(127_000)), "0.127mm");
    assert_eq!(mm(Nm(2_000_000)), "2mm");
    assert_eq!(mm(Nm(-1_500_000)), "-1.5mm");
    assert_eq!(mm(Nm(1)), "0.000001mm");
}

#[test]
fn a_violation_is_a_diagnostic_at_its_first_part_with_its_location() {
    let v = violation(
        Severity::Error,
        Some(rect(1_000_000, 2_500_000, 1_200_000, 2_600_000)),
    );
    let d = v.diagnostic();
    assert_eq!(d.code, codes::CLEARANCE);
    assert_eq!(d.path.as_deref(), Some("r1"));
    assert!(
        d.message.ends_with("within (1, 2.5)..(1.2, 2.6) mm on L1"),
        "{}",
        d.message
    );
    assert_eq!(d.arg("layer"), Some(&zap_base::diag::Value::text("L1")));
    assert_eq!(d.hints, ["also involves `r2`"]);
    let point = violation(Severity::Error, Some(rect(0, 0, 0, 0))).diagnostic();
    assert!(point.message.ends_with("at (0, 0) mm on L1"), "{}", point.message);
}

#[test]
fn marks_are_the_located_violations_with_their_severity() {
    let drc = Drc {
        target: "JlcpcbStandard2L".into(),
        notes: Vec::new(),
        violations: vec![
            violation(Severity::Error, Some(rect(0, 0, 100, 100))),
            violation(Severity::Warning, Some(rect(0, 0, 100, 100))),
            violation(Severity::Error, None),
        ],
    };
    let at = rect(0, 0, 100, 100);
    assert_eq!(
        drc.marks().collect::<Vec<_>>(),
        [(at, Severity::Error), (at, Severity::Warning)]
    );
    assert_eq!(drc.errors(), 2);
}
/// A small deterministic generator (xorshift), so the grid is checked on many layouts without a dependency.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn range(&mut self, lo: i64, hi: i64) -> i64 {
        lo + (self.next() % (hi - lo + 1) as u64) as i64
    }
}

fn random_boxes(rng: &mut Rng, n: usize) -> Vec<Rect> {
    (0..n)
        .map(|_| {
            // Mostly small boxes around the origin (negative cells too), some spanning many cells.
            let (x, y) = (rng.range(-50_000, 50_000), rng.range(-50_000, 50_000));
            let size = if rng.next().is_multiple_of(10) {
                400_000
            } else {
                3_000
            };
            let (w, h) = (rng.range(0, size), rng.range(0, size));
            Rect {
                min: Point2::new(Nm(x), Nm(y)),
                max: Point2::new(Nm(x + w), Nm(y + h)),
            }
        })
        .collect()
}

#[test]
fn the_grid_finds_exactly_the_pairs_a_full_comparison_finds() {
    use crate::drc::index::{Grid, grow, touch};
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    for round in 0..200 {
        let boxes = random_boxes(&mut rng, 2 + round % 40);
        let margin = Nm(rng.range(0, 2_000));
        let cell = Nm(rng.range(500, 20_000));
        let grid = Grid::new(&boxes, margin, cell);
        let mut expected = Vec::new();
        for i in 0..boxes.len() {
            for j in i + 1..boxes.len() {
                if touch(&grow(&boxes[i], margin), &boxes[j]) || touch(&grow(&boxes[j], margin), &boxes[i]) {
                    expected.push((i, j));
                }
            }
        }
        assert_eq!(grid.pairs(&boxes, margin), expected, "round {round}");
        // `near` may name more than touch, never fewer.
        let probe = random_boxes(&mut rng, 1)[0];
        let near = grid.near(&probe);
        for (i, b) in boxes.iter().enumerate() {
            if touch(&grow(b, margin), &probe) {
                assert!(
                    near.contains(&i),
                    "round {round}: box {i} touches the probe but is not near"
                );
            }
        }
        assert!(near.windows(2).all(|w| w[0] < w[1]), "sorted and unique");
    }
}

#[test]
fn growing_and_touching_boxes() {
    use crate::drc::index::{grow, touch};
    let r = Rect {
        min: Point2::new(Nm(0), Nm(0)),
        max: Point2::new(Nm(10), Nm(10)),
    };
    let g = grow(&r, Nm(5));
    assert_eq!(
        (g.min, g.max),
        (Point2::new(Nm(-5), Nm(-5)), Point2::new(Nm(15), Nm(15)))
    );
    let right = Rect {
        min: Point2::new(Nm(10), Nm(3)),
        max: Point2::new(Nm(20), Nm(4)),
    };
    assert!(touch(&r, &right), "boxes sharing an edge touch");
    let apart = Rect {
        min: Point2::new(Nm(11), Nm(3)),
        max: Point2::new(Nm(20), Nm(4)),
    };
    assert!(!touch(&r, &apart));
    assert!(!touch(&apart, &r));
    let above = Rect {
        min: Point2::new(Nm(3), Nm(11)),
        max: Point2::new(Nm(4), Nm(20)),
    };
    assert!(!touch(&r, &above) && !touch(&above, &r));
    let saturated = grow(
        &Rect {
            min: Point2::new(Nm(i64::MIN + 1), Nm(0)),
            max: Point2::new(Nm(i64::MAX - 1), Nm(0)),
        },
        Nm(10),
    );
    assert_eq!((saturated.min.x, saturated.max.x), (Nm(i64::MIN), Nm(i64::MAX)));
}

#[test]
fn a_report_lists_every_violation_with_its_location_in_millimeters() {
    let drc = Drc {
        target: "jlcpcb".into(),
        notes: Vec::new(),
        violations: vec![
            violation(
                Severity::Error,
                Some(rect(1_000_000, 2_500_000, 1_250_000, 3_000_000)),
            ),
            violation(Severity::Warning, None),
        ],
    };
    assert_eq!(drc.errors(), 1);
    let all = drc.diagnostics();
    assert_eq!(all.len(), 2);
    assert_eq!(all[0].arg("x"), Some(&zap_base::diag::Value::float(1.0)));
    assert_eq!(all[0].arg("y"), Some(&zap_base::diag::Value::float(2.5)));
    assert_eq!(all[0].arg("width"), Some(&zap_base::diag::Value::float(0.25)));
    assert_eq!(all[0].arg("height"), Some(&zap_base::diag::Value::float(0.5)));
    assert_eq!(all[1].arg("x"), None);
    assert_eq!(all[1].severity, Severity::Warning);
}
