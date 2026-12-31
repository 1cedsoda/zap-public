use zap_base::num::Interval;
use zap_base::units::Dim;

use crate::field::{Prefer, Score, Shape, ValueSet};

const OHM: Dim = Dim {
    exponents: [2, 1, -3, -2, 0, 0, 0, 0],
};

fn q(lo: f64, hi: f64) -> ValueSet {
    ValueSet::between(Dim::NONE, lo, hi)
}

fn assert_score(score: Score, expected: f64) {
    assert!(
        (score.value() - expected).abs() < 1e-6,
        "score {} expected {expected}",
        score.value()
    );
}

#[test]
fn lower_scores_the_worst_point() {
    let hard = q(0.0, 0.05);
    let score = Prefer::Lower(Shape::Linear).score(&q(0.0, 0.01), &hard).unwrap();
    assert_score(score, 0.8);
}

#[test]
fn higher_on_a_bounded_set() {
    let hard = q(10.0, 50.0);
    assert_score(
        Prefer::Higher(Shape::Linear)
            .score(&q(30.0, 50.0), &hard)
            .unwrap(),
        0.5,
    );
}

#[test]
fn toward_takes_the_far_side() {
    let hard = ValueSet::between(OHM, 2200.0, 10_000.0);
    let prefer = Prefer::Toward {
        target: (4700.0).into(),
        shape: Shape::Linear,
    };
    assert_score(prefer.score(&ValueSet::point(OHM, 4700.0), &hard).unwrap(), 1.0);
    let five_percent = ValueSet::between(OHM, 4465.0, 4935.0);
    assert_score(prefer.score(&five_percent, &hard).unwrap(), 1.0 - 235.0 / 2500.0);
}

#[test]
fn away_from_is_a_valley() {
    let hard = q(400e3, 2.2e6);
    let prefer = Prefer::AwayFrom {
        value: (455e3).into(),
        shape: Shape::Linear,
    };
    assert_score(prefer.score(&q(450e3, 460e3), &hard).unwrap(), 0.0);
    assert_score(prefer.score(&q(2.2e6, 2.2e6), &hard).unwrap(), 1.0);
}

#[test]
fn band_is_flat_inside() {
    let hard = q(0.005, 0.1);
    let prefer = Prefer::Band {
        ideal: Interval::new(0.02, 0.05).into(),
        shape: Shape::Linear,
    };
    assert_score(prefer.score(&q(0.03, 0.04), &hard).unwrap(), 1.0);
    assert_score(prefer.score(&q(0.005, 0.005), &hard).unwrap(), 0.0);
}

#[test]
fn steps_take_the_lowest_class_touched() {
    let hard = q(0.0, 1.0);
    let prefer = Prefer::Steps(vec![
        ((0.3e-3).into(), Score::new(1.0)),
        ((0.2e-3).into(), Score::new(0.5)),
    ]);
    assert_score(prefer.score(&q(0.25e-3, 0.35e-3), &hard).unwrap(), 0.5);
    assert_score(prefer.score(&q(0.1e-3, 0.1e-3), &hard).unwrap(), 0.0);
}

#[test]
fn asymptotic_saturates_below_the_knee() {
    let hard = q(0.0, 1e-6);
    let prefer = Prefer::Lower(Shape::Asymptotic { knee: 1e-8 });
    assert_score(prefer.score(&q(0.0, 5e-9), &hard).unwrap(), 1.0);
    assert_score(prefer.score(&q(0.0, 1e-7), &hard).unwrap(), (0.1 - 0.01) / 0.99);
}

#[test]
fn exp_falls_fast_first() {
    let score = Shape::Exp { rate: 2.0 }.score(0.5, 1.0, 1.0);
    let expected = (zap_base::num::math::exp(-1.0) - zap_base::num::math::exp(-2.0))
        / (1.0 - zap_base::num::math::exp(-2.0));
    assert_score(score, expected);
    assert!(score.value() < 0.5);
}

#[test]
fn outside_the_hard_set_scores_zero() {
    assert_score(Prefer::Any.score(&q(0.0, 1.0), &q(0.0, 1.0)).unwrap(), 1.0);
    assert_score(
        Prefer::Lower(Shape::Linear)
            .score(&q(0.0, 2.0), &q(0.0, 1.0))
            .unwrap(),
        0.0,
    );
}

#[test]
fn clipping_moves_a_target_inside() {
    let hard = ValueSet::between(OHM, 2200.0, 10_000.0);
    let clipped = Prefer::Toward {
        target: (20_000.0).into(),
        shape: Shape::Linear,
    }
    .clipped_to(&hard);
    match clipped {
        Some(Prefer::Toward { target, .. }) => assert!((target.to_f64() - 10_000.0).abs() < 1e-9),
        other => panic!("expected a clipped target, got {other:?}"),
    }
    assert!(
        Prefer::Toward {
            target: (4700.0).into(),
            shape: Shape::Linear
        }
        .clipped_to(&hard)
        .is_none()
    );
}

#[test]
fn numeric_preference_on_an_enum_is_misuse() {
    let error = Prefer::Lower(Shape::Linear)
        .score(&ValueSet::atoms(["A"]), &ValueSet::Any)
        .unwrap_err();
    assert_eq!(error.code(), "field.prefer_kind");
    assert_eq!(
        Prefer::Any
            .score(&ValueSet::Empty, &ValueSet::Any)
            .unwrap_err()
            .code(),
        "field.empty_candidate"
    );
}

#[test]
fn an_unbounded_candidate_scores_zero() {
    let hard = ValueSet::at_least(Dim::NONE, 0.0);
    let candidate = ValueSet::at_least(Dim::NONE, 1.0);
    assert_eq!(
        Prefer::Lower(Shape::Linear).score(&candidate, &hard).unwrap(),
        Score::ZERO
    );
    assert_eq!(
        Prefer::Lower(Shape::Asymptotic { knee: 1.0 })
            .score(&candidate, &hard)
            .unwrap(),
        Score::ZERO
    );
}

#[test]
fn scores_have_a_total_order_without_signed_zero() {
    assert_eq!(Score::new(-0.0).value().to_bits(), 0.0f64.to_bits());
    assert_eq!(Score::new(f64::NAN), Score::ZERO);
    assert!(Score::new(0.25) < Score::new(0.5));
    let mut scores = vec![Score::new(0.5), Score::ONE, Score::ZERO];
    scores.sort();
    assert_eq!(scores, vec![Score::ZERO, Score::new(0.5), Score::ONE]);
}

#[test]
fn a_candidate_in_a_gap_of_the_hard_set_scores_zero() {
    let hard = ValueSet::quantity_parts(OHM, [Interval::new(0.0, 1.0), Interval::new(3.0, 4.0)]);
    let in_gap = ValueSet::between(OHM, 2.0, 2.0);
    assert_eq!(
        Prefer::Lower(Shape::Linear).score(&in_gap, &hard).unwrap(),
        Score::ZERO
    );
}

#[test]
fn clipping_moves_a_target_to_the_nearest_part() {
    let hard = ValueSet::quantity_parts(OHM, [Interval::new(0.0, 1.0), Interval::new(3.0, 4.0)]);
    match (Prefer::Toward {
        target: (2.4).into(),
        shape: Shape::Linear,
    })
    .clipped_to(&hard)
    {
        Some(Prefer::Toward { target, .. }) => assert_eq!(target, 3i64.into()),
        other => panic!("expected a clipped target, got {other:?}"),
    }
}

#[test]
fn score_min_picks_the_smaller_and_eq_compares_values() {
    assert_eq!(Score::new(0.5).min(Score::new(0.2)), Score::new(0.2));
    assert_eq!(Score::new(0.2).min(Score::new(0.5)), Score::new(0.2));
    assert_ne!(Score::ZERO, Score::ONE);
    assert_eq!(Score::new(0.25).to_string(), "0.250");
}

#[test]
fn every_shape_scores_the_ideal_itself_as_one() {
    for shape in [
        Shape::Linear,
        Shape::Exp { rate: 2.0 },
        Shape::Asymptotic { knee: 0.1 },
        Shape::Step,
    ] {
        assert_eq!(shape.score(0.0, 1.0, 1.0), Score::ONE, "{shape:?}");
        assert_eq!(shape.score(f64::NAN, 1.0, 1.0), Score::ONE, "{shape:?}");
    }
    assert_eq!(Shape::Step.score(0.1, 1.0, 1.0), Score::ZERO);
}

#[test]
fn degenerate_shape_parameters_fall_back_to_linear() {
    for shape in [
        Shape::Exp { rate: 0.0 },
        Shape::Exp { rate: f64::NAN },
        Shape::Asymptotic { knee: 0.0 },
        Shape::Asymptotic { knee: f64::NAN },
    ] {
        assert_score(shape.score(0.25, 1.0, 1.0), 0.75);
    }
    // A knee beyond the span leaves nothing to saturate: linear over the span.
    assert_score(Shape::Asymptotic { knee: 2.0 }.score(0.25, 1.0, 1.0), 0.75);
    // A zero span: any distance is the far bound.
    assert_eq!(Shape::Linear.score(0.25, 0.0, 1.0), Score::ZERO);
}

#[test]
fn an_unbounded_span_compresses_with_the_scale() {
    // d = distance / (distance + scale)
    assert_score(Shape::Linear.score(1.0, f64::INFINITY, 3.0), 0.75);
    assert_score(Shape::Linear.score(2.0, f64::INFINITY, 2.0), 0.5);
    // A scale that is not finite and positive counts as 1.
    for scale in [0.0, -2.0, f64::INFINITY, f64::NAN] {
        assert_score(Shape::Linear.score(1.0, f64::INFINITY, scale), 0.5);
    }
}

#[test]
fn lower_measures_from_the_low_bound_of_the_hard_set() {
    let hard = q(10.0, 50.0);
    assert_score(
        Prefer::Lower(Shape::Linear).score(&q(10.0, 20.0), &hard).unwrap(),
        0.75,
    );
}

#[test]
fn an_unbounded_hard_side_is_scaled_by_the_largest_finite_bound() {
    // Ideal 10, distance 10, span infinite, scale 10: d = 10 / 20.
    let hard = ValueSet::at_least(Dim::NONE, 10.0);
    assert_score(
        Prefer::Lower(Shape::Linear).score(&q(10.0, 20.0), &hard).unwrap(),
        0.5,
    );
    let hard = ValueSet::at_most(Dim::NONE, -10.0);
    assert_score(
        Prefer::Higher(Shape::Linear)
            .score(&q(-20.0, -10.0), &hard)
            .unwrap(),
        0.5,
    );
}

#[test]
fn a_candidate_unbounded_on_one_side_scores_zero() {
    let hard = ValueSet::at_least(Dim::NONE, 0.0);
    let candidate = ValueSet::at_least(Dim::NONE, 5.0);
    let prefer = Prefer::AwayFrom {
        value: (0.0).into(),
        shape: Shape::Linear,
    };
    assert_eq!(prefer.score(&candidate, &hard).unwrap(), Score::ZERO);
}

#[test]
fn away_from_scores_both_sides_of_the_valley() {
    let hard = q(1.0, 10.0);
    let below = Prefer::AwayFrom {
        value: (8.0).into(),
        shape: Shape::Linear,
    };
    // 1 - (1 - 5/7)
    assert_score(below.score(&q(2.0, 3.0), &hard).unwrap(), 5.0 / 7.0);
    let above = Prefer::AwayFrom {
        value: (2.0).into(),
        shape: Shape::Linear,
    };
    // 1 - (1 - 4/8)
    assert_score(above.score(&q(6.0, 7.0), &hard).unwrap(), 0.5);
    assert_score(above.score(&q(4.0, 7.0), &q(0.0, 12.0)).unwrap(), 0.2);
}

#[test]
fn toward_scores_the_side_above_the_target() {
    let hard = q(0.0, 100.0);
    let prefer = Prefer::Toward {
        target: (10.0).into(),
        shape: Shape::Linear,
    };
    assert_score(prefer.score(&q(10.0, 30.0), &hard).unwrap(), 1.0 - 20.0 / 90.0);
}

#[test]
fn a_target_outside_the_hard_set_is_clamped_to_its_bound() {
    let hard = q(0.0, 100.0);
    let below = Prefer::Toward {
        target: (-50.0).into(),
        shape: Shape::Linear,
    };
    assert_score(below.score(&q(10.0, 20.0), &hard).unwrap(), 0.8);
    let above = Prefer::Toward {
        target: (150.0).into(),
        shape: Shape::Linear,
    };
    assert_score(above.score(&q(80.0, 90.0), &hard).unwrap(), 0.8);
}

#[test]
fn band_scores_each_side_against_its_own_span() {
    let hard = q(0.0, 100.0);
    let prefer = Prefer::Band {
        ideal: Interval::new(40.0, 60.0).into(),
        shape: Shape::Linear,
    };
    assert_score(prefer.score(&q(30.0, 50.0), &hard).unwrap(), 0.75);
    assert_score(prefer.score(&q(50.0, 70.0), &hard).unwrap(), 0.75);
    assert_score(prefer.score(&q(50.0, 60.0), &hard).unwrap(), 1.0);
    let narrow = Prefer::Band {
        ideal: Interval::new(40.0, 60.0).into(),
        shape: Shape::Linear,
    };
    assert_score(narrow.score(&q(55.0, 70.0), &q(20.0, 80.0)).unwrap(), 0.5);
}

#[test]
fn a_band_outside_the_hard_set_aims_at_the_nearer_bound() {
    let hard = q(10.0, 20.0);
    let below = Prefer::Band {
        ideal: Interval::new(0.0, 5.0).into(),
        shape: Shape::Linear,
    };
    assert_score(below.score(&q(12.0, 14.0), &hard).unwrap(), 0.6);
    let above = Prefer::Band {
        ideal: Interval::new(30.0, 40.0).into(),
        shape: Shape::Linear,
    };
    assert_score(above.score(&q(16.0, 18.0), &hard).unwrap(), 0.6);
}

#[test]
fn steps_only_count_thresholds_inside_the_candidate() {
    let hard = q(0.0, 10.0);
    let falling = Prefer::Steps(vec![((0.0).into(), Score::ONE), ((5.0).into(), Score::new(0.2))]);
    assert_eq!(falling.score(&q(1.0, 2.0), &hard).unwrap(), Score::ONE);
    let dip = Prefer::Steps(vec![((0.0).into(), Score::ONE), ((1.5).into(), Score::new(0.3))]);
    assert_score(dip.score(&q(1.0, 2.0), &hard).unwrap(), 0.3);
}

#[test]
fn clipping_a_band() {
    let hard = q(10.0, 20.0);
    let band = |lo, hi| Prefer::Band {
        ideal: Interval::new(lo, hi).into(),
        shape: Shape::Linear,
    };
    assert!(band(12.0, 15.0).clipped_to(&hard).is_none());
    match band(15.0, 30.0).clipped_to(&hard) {
        Some(Prefer::Band { ideal, .. }) => assert_eq!(ideal, Interval::new(15.0, 20.0).into()),
        other => panic!("expected a narrowed band, got {other:?}"),
    }
    match band(0.0, 5.0).clipped_to(&hard) {
        Some(Prefer::Toward { target, .. }) => assert_eq!(target, 10.0.into()),
        other => panic!("expected a target at the low bound, got {other:?}"),
    }
    match band(30.0, 40.0).clipped_to(&hard) {
        Some(Prefer::Toward { target, .. }) => assert_eq!(target, 20.0.into()),
        other => panic!("expected a target at the high bound, got {other:?}"),
    }
}
