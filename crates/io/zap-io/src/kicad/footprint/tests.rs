use super::*;
use crate::kicad::pcb::Board;
use crate::kicad::sexpr::parse;
use zap_geom::footprint::{Drill, PadKind, PadShape};
use zap_geom::layers::{Rel, SideKind};
use zap_geom::poly::Shape;

fn board() -> Board {
    Board::parse(&parse(crate::kicad::pcb::tests::SMALL).unwrap()).unwrap()
}

/// A Zap placement (`docs/07-layout.typ`): mirror across y on the bottom, rotate counterclockwise (+y up),
/// translate; for quarter turns.
fn place(fp: &PcbFootprint, local: Point2) -> (i64, i64) {
    let (mut x, y) = (local.x.0, local.y.0);
    if fp.bottom {
        x = -x;
    }
    let (rx, ry) = match zap_rotation(fp).quarter_turns() {
        Some(1) => (-y, x),
        Some(2) => (-x, -y),
        Some(3) => (y, -x),
        _ => (x, y),
    };
    (fp.at.x + rx, -fp.at.y + ry)
}

#[test]
fn library_form_reproduces_every_pad_center_when_placed() {
    let b = board();
    for fp in &b.footprints[..2] {
        let (zfp, _) = convert(&library_form(fp, Defaults::default()), Defaults::default());
        for pad in &fp.pads {
            let kicad = fp.pad_center(pad);
            let local = zfp.pad(&pad.number).unwrap().center;
            assert_eq!(
                place(fp, local),
                (kicad.x, -kicad.y),
                "{} pad {}",
                fp.reference,
                pad.number
            );
        }
    }
}

#[test]
fn top_and_bottom_copies_give_the_same_footprint() {
    let b = board();
    let d = Defaults {
        mask: b.mask_margin,
        paste: Nm::ZERO,
    };
    let (top, losses) = convert(&library_form(&b.footprints[0], d), d);
    let (bottom, _) = convert(&library_form(&b.footprints[1], d), d);
    assert!(losses.is_empty(), "{losses:?}");
    assert_eq!(top.pads, bottom.pads);
    let pad = &top.pads[0];
    assert_eq!(pad.center, Point2::new(Nm(-825_000), Nm::ZERO));
    assert_eq!(pad.size, (Nm(800_000), Nm(950_000)));
    assert_eq!(pad.shape, PadShape::RoundRect { percent: 25 });
    assert_eq!(pad.mask, Nm(50_000));
    assert_eq!(pad.paste, Some(Nm::ZERO));
    assert_eq!(top.courtyard.len(), 4);
    assert_eq!(top.fab.len(), 1);
    // The library form says `F.Cu` and keeps the board's mask margin.
    let text = library_form(&b.footprints[1], d).write();
    assert!(
        text.contains("(layer \"F.Cu\")") && !text.contains("B.Cu"),
        "{text}"
    );
    assert!(text.contains("(solder_mask_margin 0.05)"));
    let (again, _) = crate::kicad::read_footprint(&text).unwrap();
    assert_eq!(again.pads, bottom.pads);
}

#[test]
fn plated_holes_and_turned_pads() {
    let b = board();
    let (j1, losses) = convert(
        &library_form(&b.footprints[2], Defaults::default()),
        Defaults::default(),
    );
    assert_eq!(j1.pads[0].kind, PadKind::Plated(Drill::round(Nm(1_000_000))));
    assert_eq!(j1.pads[0].shape, PadShape::Oval);
    // Pads turned with their footprint are not turned in the footprint.
    assert!(losses.is_empty(), "{losses:?}");
}

#[test]
fn trapezoid_custom_chamfered_turned_and_back_pads_are_kept() {
    let text = r#"(footprint "T" (layer "F.Cu")
  (pad "1" smd trapezoid (at 0 0) (size 2 1) (rect_delta 0 0.4) (layers "F.Cu" "F.Mask"))
  (pad "2" smd rect (at 3 0 30) (size 2 1) (layers "F.Cu" "F.Mask"))
  (pad "3" smd rect (at 6 0) (size 1 2) (layers "B.Cu" "B.Mask" "B.Paste"))
  (pad "4" smd custom (at 9 0) (size 0.5 0.5) (layers "F.Cu" "F.Mask")
    (primitives (gr_poly (pts (xy -1 -1) (xy 1 -1) (xy 0 1)) (width 0) (fill yes))))
  (pad "5" smd rect (at 12 0) (size 2 2) (chamfer_ratio 0.25) (chamfer top_left) (layers "F.Cu" "F.Mask"))
)"#;
    let (fp, losses) = convert(&parse(text).unwrap(), Defaults::default());
    assert!(losses.is_empty(), "{losses:?}");
    let mm = |x: f64| Nm(zap_base::num::round::round_f64_to_i64(x * 1e6).unwrap());
    let at = |x: f64, y: f64| Point2::new(mm(x), mm(y));
    // The trapezoid: KiCad's `rect_delta` y widens the bottom (on screen) and narrows the top.
    let trapezoid = fp.pads[0].polygon.clone().expect("a polygon");
    assert_eq!(
        trapezoid,
        vec![at(-1.2, -0.5), at(-0.8, 0.5), at(0.8, 0.5), at(1.2, -0.5)]
    );
    assert_eq!(fp.pads[0].bounds().max.x, mm(1.2));
    // Turned by 30 degrees: kept as a turn, not made axis-aligned.
    assert_eq!(fp.pads[1].rotation, Angle(30_000_000));
    assert_eq!(fp.pads[1].size, (mm(2.0), mm(1.0)));
    let b = fp.pads[1].bounds();
    assert!(b.max.y.0 - b.min.y.0 > mm(1.3).0, "{b:?}");
    // Copper only on the back: a far-side pad with its paste.
    assert_eq!(fp.pads[2].kind, PadKind::SmdFar);
    assert!(fp.pads[2].paste.is_some());
    // The custom pad's polygon primitive around its position.
    assert_eq!(
        fp.pads[3].polygon,
        Some(vec![at(8.0, 1.0), at(10.0, 1.0), at(9.0, -1.0)])
    );
    // One chamfered corner: five corners, the top left cut by a quarter of the side.
    let chamfered = fp.pads[4].polygon.clone().expect("a polygon");
    assert_eq!(chamfered.len(), 5);
    assert!(chamfered.contains(&at(11.0, 0.5)) && chamfered.contains(&at(11.5, 1.0)));
}

/// The box of a ring in micrometers: left, bottom, right, top.
fn bounds<'p>(points: impl IntoIterator<Item = &'p Point2>) -> [i64; 4] {
    points
        .into_iter()
        .fold([i64::MAX, i64::MAX, i64::MIN, i64::MIN], |b, p| {
            let (x, y) = (p.x.0 / 1_000, p.y.0 / 1_000);
            [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)]
        })
}

#[test]
fn a_pad_with_a_hole_is_several_pads_of_one_number() {
    let text = r#"(footprint "Ring" (layer "F.Cu")
  (pad "1" smd custom (at 0 0) (size 0.2 0.2) (layers "F.Cu" "F.Mask")
    (primitives (gr_circle (center 1 0) (end 2 0) (width 0.2) (fill no)))))"#;
    let (fp, losses) = convert(&parse(text).unwrap(), Defaults::default());
    assert!(losses.is_empty(), "{losses:?}");
    assert!(fp.pads.len() > 1 && fp.pads.iter().all(|p| p.number == "1"));
    let all = fp.pads.iter().filter_map(|p| p.polygon.as_ref()).flatten();
    let [left, bottom, right, top] = bounds(all);
    assert!((-105..=-95).contains(&left) && (2_095..=2_105).contains(&right));
    assert!((-1_105..=-1_095).contains(&bottom) && (1_095..=1_105).contains(&top));
    let ring = fp
        .pads
        .iter()
        .filter_map(|p| Shape::polygon(p.polygon.as_ref()?).ok());
    let shapes: Vec<Shape> = ring.collect();
    let middle = Point2::new(Nm(1_000_000), Nm(300_000));
    assert!(!Shape::union_all(&shapes).contains(middle), "the hole is copper");
}

#[test]
fn openings_are_those_that_kicad_makes() {
    let text = r#"(footprint "Openings" (layer "F.Cu")
  (pad "1" smd rect (at 0 0) (size 2 2) (layers "F.Cu" "F.Mask" "F.Paste") (solder_paste_margin_ratio -0.1))
  (pad "2" smd rect (at 5 0) (size 2 1) (layers "F.Cu" "F.Mask" "F.Paste") (solder_paste_margin_ratio -0.1))
  (pad "3" smd rect (at 10 0) (size 2 1) (layers "F.Cu"))
  (pad "" smd rect (at 15 0) (size 2 1) (layers "F.Mask"))
  (pad "4" thru_hole oval (at 20 0) (size 3 1.5) (drill 0.8 (offset 0.75 0)) (layers "*.Cu" "F.Mask"))
)"#;
    let (fp, losses) = convert(&parse(text).unwrap(), Defaults::default());
    assert!(losses.is_empty(), "{losses:?}");
    let numbers: Vec<&str> = fp.pads.iter().map(|p| p.number.as_str()).collect();
    assert_eq!(numbers, ["1", "2", "3", "4"]);
    // The same share of both sides is one reach; of a longer side it is more, which no reach is.
    assert_eq!(fp.pads[0].paste, Some(Nm(-200_000)));
    assert_eq!(fp.pads[1].paste, None);
    // Without an opening the mask covers the pad.
    assert!(fp.pads[2].mask.0 < -500_000);
    let areas: Vec<_> = fp
        .areas
        .iter()
        .map(|a| (a.kind, a.rel, bounds(&a.outer)))
        .collect();
    let paste = (SideKind::Paste, Rel::Near, [4_200, -400, 5_800, 400]);
    let bare = (SideKind::Mask, Rel::Near, [14_000, -500, 16_000, 500]);
    assert_eq!(areas[..2], [paste, bare]);
    // Open on one side only, and the copper lies beside its hole.
    assert_eq!(
        (areas.len(), areas[2].0, areas[2].1),
        (3, SideKind::Mask, Rel::Near)
    );
    let copper = bounds(fp.pads[3].polygon.as_ref().unwrap());
    assert_eq!(copper, [19_250, -750, 22_250, 750]);
    assert_eq!(fp.pads[3].center, Point2::new(Nm(20_000_000), Nm(0)));
}
