use crate::layers::Side;
use zap_base::diag::Span;
use zap_base::num::{Angle, Nm, Point2};
use zap_model::{Path, PlaceAxis, Placed};

use crate::board::{Placement, Placements};

fn mm(v: i64) -> Nm {
    Nm(v * 1_000_000)
}

fn pt(x: i64, y: i64) -> Point2 {
    Point2::new(mm(x), mm(y))
}

fn p(text: &str) -> Path {
    Path::parse(text).expect("path")
}

#[test]
fn rotation_by_90_is_exact() {
    let placement = Placement::at(pt(10, 5)).rotated(Angle::RIGHT);
    let frame = placement.frame();
    assert_eq!(frame.apply_point(pt(1, 0)), Some(pt(10, 6)));
    assert_eq!(
        frame.apply_point(Point2::new(Nm(1), Nm(3))),
        Some(Point2::new(Nm(10_000_000 - 3), Nm(5_000_001)))
    );
}

#[test]
fn bottom_side_mirrors_then_rotates() {
    let bottom = Placement::at(pt(10, 0)).on(Side::Bottom);
    assert_eq!(bottom.frame().apply_point(pt(1, 2)), Some(pt(9, 2)));
    let rotated = bottom.rotated(Angle::RIGHT);
    // Mirror (1, 2) -> (-1, 2), rotate 90° -> (-2, -1).
    assert_eq!(rotated.frame().apply_point(pt(1, 2)), Some(pt(8, -1)));
}

#[test]
fn a_tool_sees_a_part_of_a_block_where_it_lies_on_the_board() {
    let mut placements = Placements::new();
    let block = Placement::at(pt(20, 0)).rotated(Angle::RIGHT);
    placements.place(p("blk"), block);
    placements.place(p("blk.r"), Placement::at(pt(1, 0)).locked());
    let seen = Placement::at(pt(20, 1)).rotated(Angle::RIGHT).locked();
    assert_eq!(placements.on_board(&p("blk.r")), Some(seen));

    // What stands on the board itself is seen as it is stated.
    let mirrored = Placement {
        mirror: Some(PlaceAxis::Y),
        ..Placement::at(pt(20, 0))
    };
    placements.place(p("blk"), mirrored);
    assert_eq!(placements.on_board(&p("blk")), Some(mirrored));
    // A package has no mirror image: it is turned.
    let turned = Placement::at(pt(19, 0)).rotated(Angle(180_000_000)).locked();
    assert_eq!(placements.on_board(&p("blk.r")), Some(turned));
    assert_eq!(placements.on_board(&p("blk.c")), None);
}

#[test]
fn nested_blocks_compose() {
    let mut placements = Placements::new();
    placements.place(p("blk"), Placement::at(pt(20, 0)).rotated(Angle::RIGHT));
    placements.place(p("blk.r"), Placement::at(pt(1, 0)).locked());
    let world = placements.world(&p("blk.r")).expect("placed");
    assert_eq!(world.frame.translation.x, mm(20));
    assert_eq!(world.frame.translation.y, mm(1));
    assert_eq!(world.frame.rotation, Angle::RIGHT);
    assert_eq!(world.side, Side::Top);
    assert!(world.locked);

    placements.place(p("blk"), Placement::at(pt(20, 0)).on(Side::Bottom));
    let world = placements.world(&p("blk.r")).expect("placed");
    assert_eq!(world.side, Side::Bottom);
    assert_eq!(world.frame.apply_point(Point2::ORIGIN), Some(pt(19, 0)));

    // A bottom child in a bottom block is back on top.
    placements.place(p("blk.r"), Placement::at(pt(1, 0)).on(Side::Bottom));
    assert_eq!(placements.world(&p("blk.r")).expect("placed").side, Side::Top);
}

#[test]
fn collection_elements_and_unplaced() {
    let mut placements = Placements::new();
    placements.place(p("blk"), Placement::at(pt(5, 5)));
    placements.place(p("blk.led[3]"), Placement::at(pt(1, 1)));
    let world = placements.world(&p("blk.led[3]")).expect("placed");
    assert_eq!(world.frame.apply_point(Point2::ORIGIN), Some(pt(6, 6)));
    assert_eq!(placements.world(&p("blk.led[2]")), None);
}

/// The poses of `spec/corpus/mirror.zap`, case `nested`.
#[test]
fn a_mirror_reaches_what_lies_inside_and_two_cancel() {
    let placed = |at: Point2, mirror: Option<PlaceAxis>, bottom: bool| Placed {
        mirror,
        bottom,
        ..Placed::at(at, Span::DETACHED)
    };
    let y = Some(PlaceAxis::Y);
    let all = [
        (p("two"), placed(pt(0, 20), y, false)),
        (p("two.l"), placed(pt(-6, 0), None, false)),
        (p("two.r"), placed(pt(6, 0), y, false)),
        (p("under"), placed(pt(0, -20), y, true)),
        (p("flat"), placed(pt(0, 0), Some(PlaceAxis::X), false)),
        (p("two.l.q"), placed(pt(4, 2), None, false)),
        (p("two.r.q"), placed(pt(4, 2), None, false)),
        (p("under.q"), placed(pt(4, 2), None, false)),
        (p("flat.q"), placed(pt(4, 2), None, false)),
    ];
    let placements = Placements::from_placed(all.iter().map(|(path, placed)| (path, placed)));
    // The origin, the point (1, 0) of the package, the side, and whether the module around lies mirrored.
    let world = |path: &str| {
        let world = placements.world(&p(path)).expect("placed");
        let at = |point| world.frame.apply_point(point).expect("in range");
        (
            at(Point2::ORIGIN),
            at(pt(1, 0)),
            world.side,
            placements.is_mirrored(&p(path)),
        )
    };
    assert_eq!(world("two.l.q"), (pt(2, 22), pt(1, 22), Side::Top, true));
    assert_eq!(world("two.r.q"), (pt(-2, 22), pt(-1, 22), Side::Top, false));
    // Turned over after the mirror: the two cancel in x, and the part is on the other side.
    assert_eq!(world("under.q"), (pt(4, -18), pt(5, -18), Side::Bottom, true));
    assert_eq!(world("flat.q"), (pt(4, -2), pt(5, -2), Side::Top, true));
}
