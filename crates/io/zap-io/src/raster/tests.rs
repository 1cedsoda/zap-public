use zap_geom::drawing::{Mark, Path, Step, Xy};

use super::ink::Ink;
use super::{Picture, outline, thin};

/// A picture of `#` (black), `.` (white) and digits between them.
fn picture(rows: &[&str]) -> Picture {
    let grey = rows.iter().flat_map(|row| row.bytes()).map(|b| match b {
        b'#' => 0,
        b'.' => 255,
        digit => (digit - b'0') * 25,
    });
    Picture {
        width: rows[0].len(),
        height: rows.len(),
        grey: grey.collect(),
    }
}

fn points(mark: &Mark) -> Vec<Vec<Xy>> {
    let one = |path: &Path| {
        let ends = path.steps.iter().map(Step::end);
        std::iter::once(path.start).chain(ends).collect()
    };
    mark.paths.iter().map(one).collect()
}

fn outlines(rows: &[&str], least: f64) -> Vec<Vec<Xy>> {
    let picture = picture(rows);
    let marks = outline::marks(&Ink::new(&picture, 127.5, least), 0.01).unwrap();
    marks.iter().flat_map(points).collect()
}

fn lines(rows: &[&str]) -> Vec<(Vec<Xy>, f64, bool)> {
    let picture = picture(rows);
    let marks = thin::marks(&Ink::new(&picture, 127.5, 0.0), 0.1).unwrap();
    let line = |m: &Mark| (points(m).remove(0), m.pen.unwrap().width, m.paths[0].closed);
    marks.iter().map(line).collect()
}

#[test]
fn an_edge_lies_where_the_brightness_passes_the_threshold() {
    // The last column is 200 of 255: the edge is 127.5 / 200 of the way to it.
    let rings = outlines(&["....", ".#8.", "...."], 0.0);
    let right = rings[0].iter().map(|p| p.0).fold(0.0, f64::max);
    assert!((right - (1.5 + 127.5 / 200.0)).abs() < 1e-12, "{rings:?}");
    // At the border it is the border.
    let rings = outlines(&["##", "##"], 0.0);
    let left = rings[0].iter().map(|p| p.0).fold(9.0, f64::min);
    assert!(left.abs() < 1e-12, "{rings:?}");
}

#[test]
fn ink_holds_together_over_corners_and_the_ground_does_not() {
    assert_eq!(outlines(&["....", ".#..", "..#.", "...."], 0.0).len(), 1);
    // A ring closed by corners has a hole.
    let ring = [".....", "..#..", ".#.#.", "..#..", "....."];
    assert_eq!(outlines(&ring, 0.0).len(), 2);
}

#[test]
fn small_spots_and_holes_are_left_out() {
    let rows = [
        "#.......", "..#####.", "..#.###.", "..#####.", "........", "...##...", "........",
    ];
    assert_eq!(outlines(&rows, 0.0).len(), 4);
    assert_eq!(outlines(&rows, 2.0).len(), 2);
    assert_eq!(outlines(&rows, 3.0).len(), 1);
}

#[test]
fn a_stroke_becomes_its_middle_with_its_width() {
    let bar = ".##########.";
    let rows = ["............", bar, bar, bar, "............"];
    let found = lines(&rows);
    let [(line, width, false)] = &found[..] else {
        panic!("{found:?}");
    };
    assert!((width - 3.0).abs() <= 0.5, "{width}");
    assert!(line.iter().all(|p| (p.1 - 2.5).abs() < 1e-9), "{line:?}");
    let (from, to) = (line[0].0.min(line[1].0), line[0].0.max(line[1].0));
    assert!(from <= 3.0 && to >= 9.0, "{line:?}");
}

#[test]
fn rings_forks_and_dots_stay_what_they_are() {
    let ring = lines(&[".......", ".#####.", ".#...#.", ".#...#.", ".#####.", "......."]);
    assert!(matches!(&ring[..], [(_, _, true)]), "{ring:?}");
    let up = "....#....";
    let cross = lines(&[".........", up, up, up, ".#######.", up, up, up, "........."]);
    assert_eq!(cross.len(), 4, "{cross:?}");
    assert!(cross.iter().all(|(line, _, _)| line.contains(&(4.5, 4.5))));
    // Neither a square of two nor a single pixel vanishes.
    let dots = lines(&["......", ".##...", ".##.#.", "......"]);
    assert_eq!(dots.len(), 2, "{dots:?}");
}

#[test]
fn a_blot_is_a_dot_as_wide_as_the_blot() {
    let row = |y: i32| -> String {
        let is_ink = |x: i32| (x - 15).pow(2) + (y - 15).pow(2) <= 144;
        (0..31).map(|x| if is_ink(x) { '#' } else { '.' }).collect()
    };
    let blot: Vec<String> = (0..31).map(row).collect();
    let rows: Vec<&str> = blot.iter().map(String::as_str).collect();
    let found = lines(&rows);
    let [(line, width, _)] = &found[..] else {
        panic!("{found:?}");
    };
    let is_near = |p: &Xy| (p.0 - 15.5).hypot(p.1 - 15.5) < 1.5;
    assert!(line.iter().all(is_near), "{line:?}");
    assert!((width - 25.0).abs() <= 2.0, "{width}");
}
