use zap_base::num::{Angle, Nm, Point2};
use zap_geom::drawing::Pick;
use zap_geom::layers::Side;
use zap_geom::mech::exchange::{Contour, Exchange, Hole, Limit, Part, Ring, Station, Subject, Tag};
use zap_geom::poly::{ArcFit, Shape, circle_points};
use zap_geom::value::TOLERANCE;

use super::{Options, baseline, changes, drawing, is_idx, read};

fn mm(v: f64) -> Nm {
    Nm((v * 1e6).round() as i64)
}

fn at(x: f64, y: f64) -> Point2 {
    Point2::new(mm(x), mm(y))
}

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Contour {
    let shape = Shape::rect(at(x0, y0), at(x1, y1)).unwrap();
    Contour::of(&shape).remove(0)
}

/// 60 by 40 mm with rounded corners and a round cutout.
fn outline() -> Contour {
    let board = Shape::rect(at(3.0, 3.0), at(57.0, 37.0)).unwrap();
    let board = board.grow(mm(3.0), TOLERANCE).unwrap();
    let hole = circle_points(at(30.0, 20.0), mm(5.0), TOLERANCE, ArcFit::Inscribed).unwrap();
    Contour::of(&board.difference(&Shape::polygon(&hole).unwrap())).remove(0)
}

fn part(name: &str, designator: &str, station: Station) -> Part {
    Part {
        tag: Tag::new(name),
        designator: designator.to_owned(),
        package: "QFN-16 <3x3>".to_owned(),
        number: "ABC&1".to_owned(),
        station,
        outline: Some(rect(-1.5, -1.5, 1.5, 1.5).outer),
        height: mm(0.9),
    }
}

fn board() -> Exchange {
    let station = |x, y, degrees: i64, side| Station {
        at: at(x, y),
        rot: Angle(degrees * 1_000_000),
        side,
    };
    Exchange {
        thickness: mm(1.6),
        outline: Some(outline()),
        outline_sequence: 1,
        holes: vec![Hole {
            tag: Tag::new("h1"),
            ring: Ring::circle(at(5.0, 5.0), mm(3.2)),
            plated: false,
            part: Some("h1".to_owned()),
            is_mounting: true,
        }],
        limits: vec![
            Limit {
                tag: Tag::new("antenna.copper"),
                inside: false,
                of: Subject::Copper,
                side: None,
                area: rect(50.0, 10.0, 60.0, 30.0),
                height: None,
            },
            Limit {
                tag: Tag::new("lid@top"),
                inside: false,
                of: Subject::Parts,
                side: Some(Side::Top),
                area: rect(10.0, 10.0, 20.0, 20.0),
                height: Some(mm(2.5)),
            },
        ],
        parts: vec![
            part("psu.u1", "U1", station(12.5, 13.25, 90, Side::Top)),
            part("r1", "R1", station(40.0, 8.0, 33, Side::Bottom)),
        ],
    }
}

#[test]
fn a_board_comes_back_as_it_went_out() {
    let board = board();
    let text = baseline(&board, &Options::default());
    assert!(is_idx(text.as_bytes()));
    let message = read(text.as_bytes()).unwrap();
    assert_eq!(message.notes, Vec::<String>::new());
    assert!(!message.is_change);
    let back = message.board;
    assert_eq!(back.thickness, board.thickness);
    assert!(back.outline.unwrap().is_close(board.outline.as_ref().unwrap()));
    assert_eq!(back.holes[0].ring.as_circle(), Some((at(5.0, 5.0), mm(3.2))));
    assert!(back.holes[0].is_mounting && !back.holes[0].plated);
    for (a, b) in back.limits.iter().zip(&board.limits) {
        assert!(a.is_close(b), "{a:?}");
        assert_eq!(a.tag, b.tag);
    }
    for (a, b) in back.parts.iter().zip(&board.parts) {
        assert_eq!(a.station, b.station);
        assert_eq!(
            (&a.designator, &a.package, &a.number),
            (&b.designator, &b.package, &b.number)
        );
        assert_eq!((a.tag.name(), a.height), (b.tag.name(), b.height));
    }
    assert_eq!(text, baseline(&board, &Options::default()));
}

#[test]
fn arcs_stay_arcs() {
    let text = baseline(&board(), &Options::default());
    let back = read(text.as_bytes()).unwrap().board.outline.unwrap();
    let arcs = |ring: &Ring| ring.sides().iter().filter(|s| s.arc.is_some()).count();
    assert_eq!((back.outer.sides().len(), arcs(&back.outer)), (8, 4));
    assert!(back.holes[0].as_circle().is_some());
}

#[test]
fn only_what_changed_is_sent_and_the_rest_stays() {
    let before = board();
    assert_eq!(changes(&before, &before, &Options::default()), None);
    let mut now = before.clone();
    now.outline = Some(rect(0.0, 0.0, 70.0, 40.0));
    now.parts[0].station.at = at(14.0, 13.25);
    now.parts.remove(1);
    now.limits.remove(0);
    let text = changes(&before, &now, &Options::default()).unwrap();
    let message = read(text.as_bytes()).unwrap();
    assert!(message.is_change);
    assert_eq!(message.board.parts.len(), 1);
    assert_eq!(message.board.parts[0].tag.sequence, 2);
    let gone: Vec<&str> = message.deleted.iter().map(String::as_str).collect();
    assert_eq!(gone, ["antenna.copper", "r1"]);
    let after = message.on(&before);
    assert!(after.outline.unwrap().is_close(now.outline.as_ref().unwrap()));
    assert_eq!(after.parts[0].station, now.parts[0].station);
    assert_eq!(
        (after.parts.len(), after.limits.len(), after.holes.len()),
        (1, 1, 1)
    );
}

#[test]
fn the_shapes_are_layers_of_a_drawing() {
    let text = baseline(&board(), &Options::default());
    let drawing = drawing(&read(text.as_bytes()).unwrap());
    let area = |layer: &str| {
        let pick = Pick {
            layer: Some(layer),
            ..Pick::default()
        };
        let region = drawing.shape(&pick).unwrap().closed().unwrap();
        region.shape().unwrap().area() as f64 / 1e12
    };
    for (layer, mm2) in [
        ("KEEPOUT_ROUTE", 200.0),
        ("antenna.copper", 200.0),
        ("KEEPOUT_COMPONENT_TOP", 100.0),
        ("lid@top", 100.0),
        ("HOLES", 8.04),
        // Without the corners and the cutout.
        ("BOARD", 2400.0 - 7.73 - 78.54),
    ] {
        assert!((area(layer) - mm2).abs() < 0.05, "{layer}: {}", area(layer));
    }
}

/// The way of version 3, in inches, sides out of order and against each other.
const OLD: &str = r#"<?xml version="1.0"?>
<f:EDMDDataSet xmlns:f="http://www.prostep.org/ecad-mcad/edmd/3.0/foundation" xmlns:p="http://www.prostep.org/ecad-mcad/edmd/3.0/pdm">
<f:Header><f:GlobalUnitLength>IN</f:GlobalUnitLength></f:Header>
<f:Body>
<f:Item id="A"><p:ItemType>assembly</p:ItemType>
 <p:ItemInstance><p:Item>B</p:Item><p:InstanceName><f:ObjectName>brd</f:ObjectName></p:InstanceName></p:ItemInstance></f:Item>
<f:Item id="B"><p:ItemType>single</p:ItemType><p:Shape>ST</p:Shape></f:Item>
<f:Stratum id="ST"><p:ShapeElement>SE</p:ShapeElement><p:StratumType>DesignLayerStratum</p:StratumType></f:Stratum>
<f:ShapeElement id="SE"><p:DefiningShape>CS</p:DefiningShape><p:Inverted>false</p:Inverted></f:ShapeElement>
<f:CurveSet2d id="CS"><p:LowerBound><p:Value>0</p:Value></p:LowerBound><p:UpperBound><p:Value>0.0625</p:Value></p:UpperBound>
 <p:DetailedGeometricModelElement>L1</p:DetailedGeometricModelElement>
 <p:DetailedGeometricModelElement>L3</p:DetailedGeometricModelElement>
 <p:DetailedGeometricModelElement>L2</p:DetailedGeometricModelElement></f:CurveSet2d>
<f:PolyLine id="L1"><p:Point>P1</p:Point><p:Point>P2</p:Point></f:PolyLine>
<f:Arc id="L2"><p:StartPoint>P2</p:StartPoint><p:EndPoint>P3</p:EndPoint><p:IncludeAngle><p:Value>180</p:Value></p:IncludeAngle></f:Arc>
<f:PolyLine id="L3"><p:Point>P1</p:Point><p:Point>P4</p:Point><p:Point>P3</p:Point></f:PolyLine>
<f:CartesianPoint id="P1"><p:X><p:Value>0</p:Value></p:X><p:Y><p:Value>0</p:Value></p:Y></f:CartesianPoint>
<f:CartesianPoint id="P2"><p:X><p:Value>2</p:Value></p:X><p:Y><p:Value>0</p:Value></p:Y></f:CartesianPoint>
<f:CartesianPoint id="P3"><p:X><p:Value>2</p:Value></p:X><p:Y><p:Value>1</p:Value></p:Y></f:CartesianPoint>
<f:CartesianPoint id="P4"><p:X><p:Value>0</p:Value></p:X><p:Y><p:Value>1</p:Value></p:Y></f:CartesianPoint>
<f:UnitLength id="IN"><p:Fundamental>in</p:Fundamental></f:UnitLength>
</f:Body>
<f:ProcessInstruction/>
</f:EDMDDataSet>"#;

#[test]
fn a_file_of_version_3_is_read_too() {
    // As an example of the standard has it, though XML allows no such name.
    let old = OLD.replace(
        "xmlns:p=",
        "xmlns:3dpart=\"x\" xsi:type=\"f:EDMDDataSet\" xmlns:p=",
    );
    let message = read(old.as_bytes()).unwrap();
    assert_eq!(message.notes, Vec::<String>::new());
    assert_eq!(message.board.thickness, mm(1.5875));
    let shape = message.board.outline.unwrap().shape().unwrap();
    let bounds = shape.bbox().unwrap();
    assert_eq!((bounds.min, bounds.max.y), (at(0.0, 0.0), mm(25.4)));
    // The half circle on the right adds half an inch.
    assert!((bounds.max.x.0 - mm(63.5).0).abs() < 2_000, "{bounds:?}");
}

#[test]
fn what_is_no_board_says_why() {
    let why = |bytes: &[u8]| read(bytes).unwrap_err().message();
    assert_eq!(
        why(b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>"),
        "this is no IDX file; its first element is `svg`"
    );
    assert!(why(b"\xff\xfe").starts_with("the file is not UTF-8"));
    assert!(!is_idx(b"<svg/>"));
}

#[test]
fn idf_has_the_board_and_a_library() {
    let idf = crate::idf::write(&board(), "node \"1\"", "2026-12-25T10:30:00Z");
    let lines: Vec<&str> = idf.board.lines().collect();
    assert_eq!(lines[0], ".HEADER");
    assert!(
        lines[1].starts_with("BOARD_FILE 3.0 \"ZapDesigner ") && lines[1].ends_with("2026/12/25.10:30:00 1")
    );
    assert_eq!(lines[2], "\"node _1_\" MM");
    assert_eq!(&lines[4..6], [".BOARD_OUTLINE ECAD", "1.6"]);
    // The cutout is a circle: its center, then a point on it with a whole turn. Found from chords, it is 1 nm off.
    let circle: Vec<Vec<f64>> = lines
        .iter()
        .filter(|l| l.starts_with("1 "))
        .map(|l| l.split(' ').map(|n| n.parse().unwrap()).collect())
        .collect();
    let expected = [[1.0, 30.0, 20.0, 0.0], [1.0, 35.0, 20.0, 360.0]];
    assert_eq!(circle.len(), 2, "{}", idf.board);
    for (a, b) in circle.iter().flatten().zip(expected.iter().flatten()) {
        assert!((a - b).abs() < 1e-5, "{circle:?}");
    }
    assert!(lines.contains(&"3.2 5 5 NPTH BOARD MTG ECAD"));
    assert!(lines.contains(&"TOP 2.5"));
    assert!(lines.contains(&"\"QFN-16 <3x3>\" \"ABC&1\" \"R1\""));
    assert!(lines.contains(&"40 8 0 33 BOTTOM PLACED"));
    assert_eq!(idf.library.matches(".ELECTRICAL\n").count(), 1);
    assert!(idf.library.contains("\"QFN-16 <3x3>\" \"ABC&1\" MM 0.9\n0 "));
}
