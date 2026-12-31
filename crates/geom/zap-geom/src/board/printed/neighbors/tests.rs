use std::sync::Arc;

use zap_model::{ComponentDef, Path};

use super::*;
use crate::board::Placement;
use crate::board::footprint::PartFootprint;
use crate::footprint::{Body3d, Pad, PadShape, PinOrder};
use crate::layers::Stackup;

const CLEAR: Nm = Nm(150_000);

fn pt(x: i64, y: i64) -> Point2 {
    Point2::new(Nm(x * 1_000), Nm(y * 1_000))
}

fn pad(number: &str, x: i64, y: i64) -> Pad {
    Pad {
        number: number.to_owned(),
        signal: None,
        center: pt(x, y),
        size: (Nm(1_500_000), Nm(600_000)),
        shape: PadShape::Rect,
        kind: PadKind::Smd,
        mask: Nm(50_000),
        paste: None,
        rotation: zap_base::num::Angle::ZERO,
        polygon: None,
    }
}

fn line(from: (i64, i64), to: (i64, i64)) -> Line {
    Line {
        points: vec![pt(from.0, from.1), pt(to.0, to.1)],
        width: Nm(120_000),
        closed: false,
    }
}

fn footprint(pads: Vec<Pad>, silk: Vec<Line>) -> Footprint {
    Footprint {
        name: "test".to_owned(),
        pads,
        courtyard: Vec::new(),
        silk,
        fab: Vec::new(),
        areas: Vec::new(),
        body: Body3d::default(),
        pin_order: PinOrder::Sequential,
    }
}

fn mark() -> Line {
    line((-3_450, 1_200), (-1_950, 1_200))
}

/// Four pads in two columns, the sides of the body above and below them and a mark over pad 1, at the upper left.
fn chip() -> Footprint {
    let pads = vec![
        pad("1", -2_700, 635),
        pad("2", -2_700, -635),
        pad("3", 2_700, -635),
        pad("4", 2_700, 635),
    ];
    let sides = [
        line((-1_950, -1_200), (1_950, -1_200)),
        line((-1_950, 1_200), (1_950, 1_200)),
    ];
    footprint(pads, [vec![mark()], sides.to_vec()].concat())
}

fn beside(at: (i64, i64), turned: bool) -> (Board, Vec<Diagnostic>) {
    trimmed(chip(), at, turned)
}

/// `u`, a part with `footprint` at 10 mm, 10 mm, and `c`, a single pad at `at` from it; what [`trim_silk`] makes of them.
fn trimmed(footprint_of_u: Footprint, at: (i64, i64), turned: bool) -> (Board, Vec<Diagnostic>) {
    let mut design = Design::new();
    design.define_component(ComponentDef::new("Top")).unwrap();
    design.define_component(ComponentDef::new("P").part()).unwrap();
    design.instantiate(Path::root(), "Top", Span::DETACHED).unwrap();
    let mut footprints = Footprints::default();
    let mut board = Board::rectangle(Nm(20_000_000), Nm(20_000_000), Stackup::two_layer_fr4());
    let one = footprint(vec![pad("1", 0, 0)], Vec::new());
    for (name, made, at) in [("u", footprint_of_u, (0, 0)), ("c", one, at)] {
        let path = Path::parse(name).unwrap();
        design.instantiate(path.clone(), "P", Span::DETACHED).unwrap();
        let mut placement = Placement::at(pt(10_000 + at.0, 10_000 + at.1));
        if turned && name == "c" {
            placement.side = Side::Bottom;
        }
        board.place(path.clone(), placement);
        let part = PartFootprint {
            pins: vec![None; made.pads.len()],
            footprint: Arc::new(made),
            joined: Vec::new(),
            placeholder: false,
            diagnostics: Vec::new(),
        };
        footprints.parts.insert(path, part);
    }
    let found = trim_silk(&design, &mut board, &footprints, CLEAR, &mut SilkCache::default());
    (board, found)
}

fn printed(board: &Board) -> Vec<Line> {
    let part = Path::parse("u").unwrap();
    let frame = board.placements.world(&part).unwrap().frame;
    board.printed(&part, &frame, &chip().silk).unwrap()
}

#[test]
fn a_line_ends_before_the_pad_of_another_part() {
    // Over the middle of the upper side.
    let (board, found) = beside((0, 1_300), false);
    assert_eq!(found, []);
    let lines = printed(&board);
    assert_eq!(
        lines.len(),
        4,
        "the mark, the lower side and what is left of the upper one"
    );
    let opening = Shape::rect(pt(9_200, 10_950), pt(10_800, 11_650)).unwrap();
    for line in &lines {
        let ink = crate::poly::stroke(
            &line.points,
            crate::poly::StrokeStyle::track(line.width),
            Nm(1_000),
        );
        let close = crate::poly::clearance_violation(&opening, &ink.unwrap(), CLEAR, Nm(1_000));
        assert!(close.unwrap().is_empty(), "{line:?}");
    }
    // No more is left out than the distance asks for.
    let ends = lines.iter().flat_map(|l| &l.points).map(|p| p.x.0);
    let last = ends.filter(|x| *x < 9_200_000 && *x > 8_100_000).max().unwrap();
    assert!((8_980_000..=8_990_000).contains(&last), "{last}");
}

#[test]
fn an_area_keeps_clear_of_the_pad_of_another_part() {
    let area = Filled {
        kind: SideKind::Silk,
        rel: Rel::Near,
        outer: vec![
            pt(-1_000, -1_000),
            pt(1_000, -1_000),
            pt(1_000, 1_000),
            pt(-1_000, 1_000),
        ],
        holes: Vec::new(),
    };
    let mut logo = footprint(Vec::new(), Vec::new());
    logo.areas = vec![area.clone()];
    let ink = |turned: bool| {
        let (board, _) = trimmed(logo.clone(), (0, 1_000), turned);
        let part = Path::parse("u").unwrap();
        let frame = board.placements.world(&part).unwrap().frame;
        let left = board.filled(&part, &frame, &area).unwrap();
        Shape::union_all(&left.iter().filter_map(Filled::shape).collect::<Vec<_>>())
    };
    let opening = Shape::rect(pt(9_200, 10_650), pt(10_800, 11_350)).unwrap();
    let close = crate::poly::clearance_violation(&opening, &ink(false), CLEAR, Nm(1_000));
    assert!(close.unwrap().is_empty());
    let whole = Shape::rect(pt(9_000, 9_000), pt(11_000, 11_000)).unwrap();
    assert_eq!(ink(true).area(), whole.area(), "a pad on the other side");
    assert!(ink(false).area() < whole.area());
}

#[test]
fn a_part_on_the_other_side_or_farther_off_cuts_nothing() {
    for (at, turned) in [((0, 1_300), true), ((0, 1_800), false)] {
        let (board, found) = beside(at, turned);
        assert_eq!(found, []);
        assert!(board.silk_gaps.is_empty());
        assert_eq!(printed(&board).len(), 3);
    }
}

#[test]
fn a_mark_that_is_cut_away_is_a_finding() {
    let (_, found) = beside((-2_700, 1_600), false);
    let [found] = &found[..] else {
        panic!("{found:?}");
    };
    assert_eq!(found.code, codes::PIN_MARK_CUT);
    assert!(
        found.message.contains("`u`") && found.message.contains("`c`"),
        "{}",
        found.message
    );
    // Only its outer end.
    let (board, found) = beside((-3_900, 1_600), false);
    assert_eq!(found, []);
    assert_eq!(board.silk_gaps.len(), 1);
}

#[test]
fn the_mark_of_a_footprint_is_the_line_without_a_mirror_image() {
    assert_eq!(pin_mark(&chip()), Some(&mark()));
    let mut unmarked = chip();
    unmarked.silk.remove(0);
    assert_eq!(pin_mark(&unmarked), None);
    let mut two = chip();
    two.silk.push(line((3_450, 1_200), (1_950, 1_200)));
    assert_eq!(pin_mark(&two), None, "a mark at both ends marks none");
}
