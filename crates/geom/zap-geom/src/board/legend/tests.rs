use zap_base::num::{Nm, Point2};

use super::*;

fn pt(x: i64, y: i64) -> Point2 {
    Point2::new(Nm(x), Nm(y))
}

#[test]
fn text_is_six_units_per_character_less_the_last_gap() {
    assert_eq!(text_size("R1", Nm(600)), (Nm(1000), Nm(600)));
    assert_eq!(text_size("", Nm(600)).0, Nm(0));
}

#[test]
fn strokes_are_centered_turned_and_mirrored() {
    let flat = text_strokes("L", pt(1000, 1000), Nm(600), false, false);
    // `L`: from the top left down and right, in a 400 x 600 box around the center.
    assert_eq!(flat, vec![vec![pt(800, 1300), pt(800, 700), pt(1200, 700)]]);
    let mirrored = text_strokes("L", pt(0, 0), Nm(600), false, true);
    assert_eq!(mirrored, vec![vec![pt(200, 300), pt(200, -300), pt(-200, -300)]]);
    let turned = text_strokes("L", pt(0, 0), Nm(600), true, false);
    assert_eq!(turned, vec![vec![pt(-300, -200), pt(300, -200), pt(300, 200)]]);
}

#[test]
fn every_designator_character_has_its_own_glyph() {
    let fallback = glyph('?');
    for c in ('A'..='Z').chain('0'..='9') {
        assert_ne!(glyph(c), fallback, "{c}");
    }
}

#[test]
fn points_inside_the_outline() {
    let square = [pt(0, 0), pt(10, 0), pt(10, 10), pt(0, 10)];
    assert!(inside(&square, (5, 5)));
    assert!(!inside(&square, (11, 5)));
    assert!(!inside(&square, (5, -1)));
}

#[test]
fn a_slanted_text_leans_the_way_it_reads() {
    for (vertical, mirror) in [(false, false), (false, true), (true, false), (true, true)] {
        let c = pt(1000, 2000);
        let upright = text_strokes("I", c, Nm(1000), vertical, mirror);
        let leaning = super::slanted(upright.clone(), c, vertical, mirror);
        let points = |s: &[Vec<Point2>]| s.iter().flatten().copied().collect::<Vec<_>>();
        for (p, q) in points(&upright).into_iter().zip(points(&leaning)) {
            // Up is where the text's top is, on is where it is read to.
            let (up, on) = match vertical {
                true => (c.x.0 - p.x.0, q.y.0 - p.y.0),
                false => (p.y.0 - c.y.0, q.x.0 - p.x.0),
            };
            assert_eq!(on, if mirror { -up / 5 } else { up / 5 }, "{vertical} {mirror}");
            assert!(if vertical { p.x == q.x } else { p.y == q.y });
        }
    }
}

/// The box of a connector above a hole takes the place above it: the designator of the hole goes elsewhere, even where it
/// may lie over the courtyard of the connector.
#[test]
fn a_designator_keeps_clear_of_the_lines_of_other_parts() {
    let outline = [
        pt(0, 0),
        pt(20_000_000, 0),
        pt(20_000_000, 20_000_000),
        pt(0, 20_000_000),
    ];
    let style = LegendStyle::default();
    let part = (8_000_000, 8_000_000, 11_000_000, 11_000_000);
    let path = Path::parse("h").unwrap();
    let mut obstacles = Obstacles::default();
    let free = spot(&path, "H3", Side::Top, part, &obstacles, &outline, &style).unwrap();
    let line = (5_000_000, free.2.3 + 100_000, 15_000_000, free.2.3 + 200_000);
    obstacles.lines[0].push(grow(line, style.line_gap.0));
    obstacles.line_owners[0].push(Path::parse("j").unwrap());
    let (_, _, rect) = spot(&path, "H3", Side::Top, part, &obstacles, &outline, &style).unwrap();
    let apart = (line.1 - rect.3)
        .max(rect.1 - line.3)
        .max(line.0 - rect.2)
        .max(rect.0 - line.2);
    assert!(apart >= style.line_gap.0, "{rect:?} {line:?}");
}
/// Two designators at the best place of two parts side by side would read as one word: the second goes elsewhere.
#[test]
fn two_designators_never_read_as_one_word() {
    let outline = [
        pt(0, 0),
        pt(20_000_000, 0),
        pt(20_000_000, 20_000_000),
        pt(0, 20_000_000),
    ];
    let style = LegendStyle::default();
    let part = |x: i64| (x, 10_000_000, x + 900_000, 11_800_000);
    for apart in [1_000_000, 1_600_000, 2_000_000, 2_200_000, 4_000_000] {
        let mut obstacles = Obstacles::default();
        let mut places = Vec::new();
        for (name, x) in [("R5", 8_000_000), ("R4", 8_000_000 + apart)] {
            let path = Path::parse(name).unwrap();
            let found = spot(&path, name, Side::Top, part(x), &obstacles, &outline, &style);
            let (_, vertical, rect) = found.unwrap();
            obstacles.legends[0].push(rect);
            obstacles.around_legends[0].push(spaced(rect, vertical, &style));
            places.push(rect);
        }
        let (a, b) = (places[0], places[1]);
        let (x, y) = ((b.0 - a.2).max(a.0 - b.2), (b.1 - a.3).max(a.1 - b.3));
        assert!(
            x >= style.word_gap.0 || y >= style.line_gap.0,
            "{apart}: {a:?} {b:?}"
        );
    }
}
