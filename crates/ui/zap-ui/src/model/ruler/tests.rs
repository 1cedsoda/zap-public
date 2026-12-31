use zap_base::num::Point2;

use super::*;

fn scale(start: f64, per_pixel: f64, length: f64) -> Scale {
    Scale {
        start,
        per_pixel,
        length,
    }
}

fn labels(ticks: &[Tick]) -> Vec<&str> {
    ticks.iter().filter_map(|t| t.label.as_deref()).collect()
}

#[test]
fn labels_are_round_values_that_have_room() {
    // 20 µm a pixel: 64 pixels are 1.28 mm, so every 2 mm is labelled.
    let ticks = scale(-3e6, 20_000.0, 400.0).ticks(LengthUnit::Mm);
    assert_eq!(labels(&ticks), ["-2", "0", "2", "4"]);
    let zero = ticks.iter().find(|t| t.label.as_deref() == Some("0")).unwrap();
    assert!((zero.at - 150.0).abs() < 1e-3);
    // Four parts of 0.5 mm, 25 pixels each.
    assert!((ticks[1].at - ticks[0].at - 25.0).abs() < 1e-3);
}

#[test]
fn every_zoom_and_unit_keeps_its_labels_apart() {
    for unit in LengthUnit::ALL {
        let mut nm_per_pixel = 10.0;
        while nm_per_pixel < 1e7 {
            let ticks = scale(-7.7 * nm_per_pixel, nm_per_pixel, 1000.0).ticks(unit);
            let at: Vec<f32> = ticks.iter().filter(|t| t.label.is_some()).map(|t| t.at).collect();
            assert!(
                (2..=16).contains(&at.len()),
                "{unit:?} {nm_per_pixel}: {}",
                at.len()
            );
            assert!(
                at.windows(2).all(|w| w[1] - w[0] >= 63.9),
                "{unit:?} {nm_per_pixel}"
            );
            assert!(
                ticks.windows(2).all(|w| w[1].at - w[0].at >= 9.9),
                "{unit:?} {nm_per_pixel}"
            );
            nm_per_pixel *= 1.37;
        }
    }
}

#[test]
fn labels_have_the_digits_of_their_step() {
    assert_eq!(label(15, -1), "1.5");
    assert_eq!(label(-5, -2), "-0.05");
    assert_eq!(label(20, -1), "2");
    assert_eq!(label(3, 2), "300");
    assert_eq!(label(0, -3), "0");
}

#[test]
fn the_left_ruler_runs_against_y_and_a_mirrored_top_one_against_x() {
    let mut camera = PlanCamera::new(Point2::new(Nm(1_000), Nm(2_000)), Nm(10));
    let viewport = Viewport {
        width: 200,
        height: 100,
    };
    let (top, left) = Scale::of(&camera, viewport, 2.0);
    assert!((top.at(Nm(1_000)) - 50.0).abs() < 1e-3 && (left.at(Nm(2_000)) - 25.0).abs() < 1e-3);
    assert!((top.at(Nm(2_000)) - 100.0).abs() < 1e-3 && left.at(Nm(2_500)) < 1e-3);
    camera.mirror = true;
    let (top, _) = Scale::of(&camera, viewport, 2.0);
    assert!(top.at(Nm(2_000)).abs() < 1e-3);
}
