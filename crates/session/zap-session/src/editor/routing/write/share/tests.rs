use zap_base::num::{Nm, Point2};
use zap_model::ViaKind;

use super::{Course, Drilled, Piece, Side};

const WIDTH: Nm = Nm(200_000);

fn at((x, y): (i64, i64)) -> Point2 {
    Point2::new(Nm(x), Nm(y))
}

fn via(place: (i64, i64)) -> Drilled {
    Drilled {
        at: at(place),
        diameter: Nm(600),
        drill: Nm(300),
        span: (0, 1),
        kind: ViaKind::Through,
    }
}

fn course(runs: &[(usize, &[(i64, i64)])], vias: &[Drilled]) -> Course {
    let runs: Vec<_> = runs
        .iter()
        .map(|(layer, points)| (*layer, WIDTH, points.iter().copied().map(at).collect()))
        .collect();
    Course::drawn(&runs, vias)
}

/// Corners as x, y and the layer from there on, and the two ends.
type Shown = (Vec<(i64, i64, usize)>, [Side; 2]);
/// The corners of each piece with the layer from there on, and how it ends.
fn shown(pieces: &[Piece]) -> Vec<Shown> {
    let corners = |p: &Piece| {
        let all = p.course.corners.iter();
        all.map(|c| (c.at.x.0, c.at.y.0, c.layer)).collect()
    };
    pieces.iter().map(|p| (corners(p), p.sides)).collect()
}

#[test]
fn a_shared_beginning_is_left_out_whatever_corners_it_has() {
    let first = course(&[(0, &[(0, 0), (10, 0), (10, 20)])], &[]);
    let second = course(&[(0, &[(0, 0), (10, 0), (10, 5), (30, 5)])], &[]);
    assert_eq!(
        shown(&second.without(&[&first], false)),
        [(vec![(10, 5, 0), (30, 5, 0)], [Side::On(0), Side::Own])]
    );
    // The other way round it is the same copper.
    assert_eq!(
        shown(&first.without(&[&second], false)),
        [(vec![(10, 5, 0), (10, 20, 0)], [Side::On(0), Side::Own])]
    );
}

#[test]
fn a_shared_middle_leaves_two_pieces_and_a_whole_one_none() {
    let first = course(&[(0, &[(10, -10), (10, 0), (20, 0), (20, -10)])], &[]);
    let second = course(&[(0, &[(0, 0), (30, 0)])], &[]);
    assert_eq!(
        shown(&second.without(&[&first], false)),
        [
            (vec![(0, 0, 0), (10, 0, 0)], [Side::Own, Side::On(0)]),
            (vec![(20, 0, 0), (30, 0, 0)], [Side::On(0), Side::Own]),
        ]
    );
    let short = course(&[(0, &[(20, 0), (12, 0)])], &[]);
    assert!(short.without(&[&second], false).is_empty());
}

#[test]
fn copper_that_only_crosses_or_lies_on_another_layer_is_not_shared() {
    let line = course(&[(0, &[(0, 0), (30, 0)])], &[]);
    let across = course(&[(0, &[(10, -5), (10, 0), (10, 5)])], &[]);
    let below = course(&[(1, &[(0, 0), (30, 0)])], &[]);
    let left = line.without(&[&across, &below], false);
    assert_eq!(
        shown(&left),
        [(vec![(0, 0, 0), (30, 0, 0)], [Side::Own, Side::Own])]
    );
}

#[test]
fn a_via_belongs_to_the_one_that_has_it() {
    let vias = [via((10, 0))];
    let both = course(&[(0, &[(0, 0), (10, 0)]), (1, &[(10, 0), (20, 0)])], &vias);
    let on = course(&[(0, &[(0, 0), (10, 0)]), (1, &[(10, 0), (10, 9)])], &vias);
    // Where the two part, the via is there already.
    assert_eq!(
        shown(&on.without(&[&both], false)),
        [(vec![(10, 0, 1), (10, 9, 1)], [Side::On(0), Side::Own])]
    );
    // One that stays on top has none to give: it is the first item after the end on the other track.
    let top = course(&[(0, &[(0, 0), (30, 0)])], &[]);
    let left = both.without(&[&top], false);
    assert_eq!(
        shown(&left),
        [(vec![(10, 0, 0), (10, 0, 1), (20, 0, 1)], [Side::On(0), Side::Own])]
    );
    assert!(!left[0].course.corners[0].is_via() && left[0].course.corners[1].is_via());
}

#[test]
fn a_marked_place_becomes_a_corner_once() {
    let mut line = course(&[(0, &[(0, 0), (30, 0)])], &[]);
    line.mark(at((10, 0)));
    line.mark(at((10, 0)));
    let corners: Vec<Point2> = line.corners.iter().map(|c| c.at).collect();
    assert_eq!(corners, [at((0, 0)), at((10, 0)), at((30, 0))]);
}
