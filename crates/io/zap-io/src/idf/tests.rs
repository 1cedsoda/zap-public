use zap_base::num::{Angle, Nm, Point2};
use zap_geom::layers::Side;
use zap_geom::mech::exchange::{Contour, Exchange, Hole, Limit, Part, Ring, Station, Subject, Tag};
use zap_geom::poly::Shape;
use zap_geom::value::TOLERANCE;

use super::{is_idf, read, write};

fn mm(v: f64) -> Nm {
    Nm((v * 1e6).round() as i64)
}

fn at(x: f64, y: f64) -> Point2 {
    Point2::new(mm(x), mm(y))
}

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Contour {
    Contour::of(&Shape::rect(at(x0, y0), at(x1, y1)).unwrap()).remove(0)
}

fn hole(name: &str, x: f64, d: f64) -> Hole {
    Hole {
        tag: Tag::new(name),
        ring: Ring::circle(at(x, 5.0), mm(d)),
        plated: false,
        part: Some(name.to_owned()),
        is_mounting: true,
    }
}

fn limit(name: &str, of: Subject, side: Option<Side>, height: Option<Nm>) -> Limit {
    Limit {
        tag: Tag::new(name),
        inside: false,
        of,
        side,
        area: rect(10.0, 10.0, 20.0, 20.0),
        height,
    }
}

/// 60 by 40 mm with rounded corners and a cutout; a part on each side.
fn board() -> Exchange {
    let outer = Shape::rect(at(3.0, 3.0), at(57.0, 37.0)).unwrap();
    let mut outline = Contour::of(&outer.grow(mm(3.0), TOLERANCE).unwrap()).remove(0);
    outline.holes = vec![Ring::circle(at(30.0, 20.0), mm(10.0))];
    let part = |name: &str, designator: &str, x: f64, side: Side| Part {
        tag: Tag::new(name),
        designator: designator.to_owned(),
        package: "QFN 16".to_owned(),
        number: "ABC".to_owned(),
        station: Station {
            at: at(x, 8.0),
            rot: Angle(33_500_000),
            side,
        },
        outline: Some(rect(-1.5, -1.5, 1.5, 1.5).outer),
        height: mm(0.9),
    };
    let mut pin = hole("j1.1", 40.0, 1.0);
    pin.is_mounting = false;
    pin.plated = true;
    Exchange {
        thickness: mm(1.6),
        outline: Some(outline),
        outline_sequence: 1,
        holes: vec![pin, hole("h1", 5.0, 3.2), hole("h2", 55.0, 3.2)],
        limits: vec![
            limit("antenna", Subject::Copper, None, None),
            limit("vias", Subject::Vias, None, None),
            limit("lid@top", Subject::Parts, Some(Side::Top), Some(mm(2.5))),
        ],
        parts: vec![
            part("psu.u1", "U1", 12.5, Side::Top),
            part("r1", "R1", 40.0, Side::Bottom),
        ],
    }
}

fn file(board: &Exchange) -> String {
    write(board, "node", "2026-12-25T10:30:00Z").board
}

#[test]
fn a_board_comes_back_with_its_names() {
    let known = board();
    let text = file(&known);
    assert!(is_idf(text.as_bytes()) && !is_idf(b"<x/>"));
    let message = read(text.as_bytes(), &known).unwrap();
    assert_eq!((message.is_change, message.notes.len()), (false, 0));
    let back = message.board;
    assert!(back.outline.unwrap().is_close(known.outline.as_ref().unwrap()));
    assert_eq!((back.thickness, &back.parts), (known.thickness, &known.parts));
    for (new, old) in back.holes.iter().zip(&known.holes) {
        assert_eq!((&new.tag, new.ring.as_circle()), (&old.tag, old.ring.as_circle()));
    }
    for (new, old) in back.limits.iter().zip(&known.limits) {
        assert!(new.is_close(old) && new.tag == old.tag, "{new:?}");
    }
    assert_eq!((back.holes.len(), back.limits.len()), (3, 3));
}

#[test]
fn what_moved_keeps_its_name_where_only_one_can_have_moved() {
    let known = board();
    let mut theirs = board();
    theirs.holes[1].ring = Ring::circle(at(6.0, 5.0), mm(3.2));
    theirs.holes[2].ring = Ring::circle(at(55.0, 5.0), mm(4.0));
    theirs.holes.push(hole("theirs", 20.0, 2.7));
    theirs.limits[0].area = rect(10.0, 10.0, 25.0, 20.0);
    theirs
        .limits
        .push(limit("theirs", Subject::Copper, Some(Side::Top), None));
    let back = read(file(&theirs).as_bytes(), &known).unwrap().board;
    let of = |name: &str| {
        back.holes
            .iter()
            .find(|h| h.tag.is(name))
            .unwrap()
            .ring
            .as_circle()
    };
    assert_eq!(of("h1"), Some((at(6.0, 5.0), mm(3.2))));
    assert_eq!(of("h2"), Some((at(55.0, 5.0), mm(4.0))));
    assert_eq!(of("hole@20000000,5000000"), Some((at(20.0, 5.0), mm(2.7))));
    let names: Vec<&str> = back.limits.iter().map(|l| l.tag.name()).collect();
    assert_eq!(names, ["antenna", "vias", "lid@top", "KEEPOUT_1"]);
    assert!(back.limits[0].is_close(&theirs.limits[0]));

    // Two of one size somewhere else: nobody can say which is which.
    theirs = board();
    theirs.holes[1].ring = Ring::circle(at(8.0, 9.0), mm(3.2));
    theirs.holes[2].ring = Ring::circle(at(50.0, 9.0), mm(3.2));
    let back = read(file(&theirs).as_bytes(), &known).unwrap().board;
    assert!(!back.holes.iter().any(|h| h.tag.is("h1") || h.tag.is("h2")));
}

#[test]
fn thousandths_arcs_and_comments_are_read() {
    // A slot: two straight sides and two half circles, one of them given as an arc to the right going the other way.
    let text = "# made by hand
.HEADER
BOARD_FILE 3.0 \"a tool\" 2026/12/25.10:00:00 1
\"my board\" THOU
.END_HEADER
.BOARD_OUTLINE MCAD
62
0 0 0 0
0 1000 0 0
0 1000 400 180
0 0 400 0
0 0 0 180
.END_BOARD_OUTLINE
.PLACE_REGION MCAD
TOP power
0 0 0 0
.END_PLACE_REGION
";
    let message = read(text.as_bytes(), &Exchange::default()).unwrap();
    assert_eq!(
        message.notes,
        ["the file has a section `place region`, which is not read"]
    );
    let area = message.board.outline.unwrap().shape().unwrap();
    let around = area.bbox().unwrap();
    let near = |a: Nm, mil: i64| (a.0 - mil * 25_400).abs() < 10_000;
    assert!(near(around.min.x, -200) && near(around.max.x, 1200), "{around:?}");
    assert!(near(around.min.y, 0) && near(around.max.y, 400), "{around:?}");
}

#[test]
fn what_is_no_board_says_why() {
    let why = |text: &str| read(text.as_bytes(), &Exchange::default()).unwrap_err().message();
    assert_eq!(why(""), "this is no IDF file; it has no header");
    let library = write(&board(), "node", "2026-12-25T10:30:00Z").library;
    assert_eq!(
        why(&library),
        "line 2: this is a `LIBRARY_FILE`; the board is in the `.emn` file"
    );
    let head = ".HEADER\nBOARD_FILE 3.0 x y 1\nn MM\n.END_HEADER\n";
    assert_eq!(
        why(&head.replace("3.0", "2.0")),
        "line 2: version 2.0 of IDF is not read, only 3.0"
    );
    assert_eq!(
        why(&format!("{head}.PLACEMENT\n")),
        "line 5: the section has no end"
    );
    assert_eq!(
        why(&format!(
            "{head}.BOARD_OUTLINE X\n1.6\n0 a 0 0\n.END_BOARD_OUTLINE\n"
        )),
        "line 7: `a` is no number"
    );
}
