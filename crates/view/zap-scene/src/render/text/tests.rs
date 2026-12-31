use crate::{HAlign, Item, Layer, LayerRole, Text, VAlign};
use zap_base::color::Rgba;
use zap_base::num::{Angle, Nm, Point2};

use crate::render::tess::{FlatGeometry, Kind, tessellate_layer};

const MM: i64 = 1_000_000;

fn text(s: &str, rotation_deg: i64, h: HAlign, v: VAlign, mirrored: bool) -> Text {
    Text {
        anchor: Point2 {
            x: Nm(5 * MM),
            y: Nm(-3 * MM),
        },
        text: s.to_owned(),
        height: Nm(MM),
        rotation: Angle(rotation_deg * 1_000_000),
        h_align: h,
        v_align: v,
        mirrored,
        italic: false,
    }
}

fn draw(t: Text) -> FlatGeometry {
    let mut layer = Layer::new("silk", LayerRole::Silk, Rgba::WHITE, 0);
    layer.items.push(Item::new(t));
    tessellate_layer(&layer, 0.001, &|_| 0)
}

/// The bounding box of the triangles relative to the anchor, in mm: (min x, min y, max x, max y).
fn bbox(g: &FlatGeometry) -> (f64, f64, f64, f64) {
    assert!(!g.indices.is_empty(), "no triangles");
    bbox_of(g, Kind::Outline)
}

fn bbox_of(g: &FlatGeometry, kind: Kind) -> (f64, f64, f64, f64) {
    g.vertices
        .iter()
        .filter(|v| v.kind == kind)
        .fold((f64::MAX, f64::MAX, f64::MIN, f64::MIN), |b, v| {
            let [x, y] = v.absolute_mm();
            let (x, y) = (x - 5.0, y + 3.0);
            (b.0.min(x), b.1.min(y), b.2.max(x), b.3.max(y))
        })
}

/// The glyph quads small text is drawn from lie around the outlines, by the atlas's margin.
#[test]
fn quads_frame_the_outlines_of_every_glyph_with_ink() {
    for rotation in [0, 90] {
        for mirrored in [false, true] {
            let g = draw(text("R1 k", rotation, HAlign::Left, VAlign::Middle, mirrored));
            let quads = g.vertices.iter().filter(|v| v.kind == Kind::Glyph).count();
            assert_eq!(quads, 3 * 4);
            let (ink, quad) = (bbox(&g), bbox_of(&g, Kind::Glyph));
            // 16 to 34 texels of 48 per cap height.
            for around in [ink.0 - quad.0, ink.1 - quad.1, quad.2 - ink.2, quad.3 - ink.3] {
                assert!(around > 0.3 && around < 0.75, "{around} {rotation} {mirrored}");
            }
        }
    }
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 0.02
}

#[test]
fn a_capital_sits_on_the_baseline_one_cap_height_tall() {
    let (x0, y0, x1, y1) = bbox(&draw(text("H", 0, HAlign::Left, VAlign::Baseline, false)));
    assert!(near(y0, 0.0) && near(y1, 1.0), "{y0} {y1}");
    assert!(x0 >= 0.0 && x1 < 1.0 && x1 - x0 > 0.5, "{x0} {x1}");
}

#[test]
fn alignment_centres_and_aligns_at_the_anchor() {
    let (x0, y0, x1, y1) = bbox(&draw(text("HH", 0, HAlign::Center, VAlign::Middle, false)));
    assert!(near(x0, -x1), "centred: {x0} {x1}");
    assert!(near(y0, -0.5) && near(y1, 0.5), "middle: {y0} {y1}");
    let (_, _, x1, y1) = bbox(&draw(text("H", 0, HAlign::Right, VAlign::Top, false)));
    assert!(x1 <= 0.0 && x1 > -0.2 && near(y1, 0.0), "right top: {x1} {y1}");
}

#[test]
fn rotated_text_runs_up_and_mirrored_text_runs_left() {
    let flat = bbox(&draw(text("HHH", 0, HAlign::Left, VAlign::Baseline, false)));
    // A quarter turn counterclockwise: the run goes up, the glyphs' tops point to -x.
    let (x0, y0, x1, y1) = bbox(&draw(text("HHH", 90, HAlign::Left, VAlign::Baseline, false)));
    assert!(near(x0, -1.0) && near(x1, 0.0), "{x0} {x1}");
    assert!(near(y0, flat.0) && near(y1, flat.2), "{y0} {y1} vs {flat:?}");
    let (x0, _, x1, _) = bbox(&draw(text("HHH", 0, HAlign::Left, VAlign::Baseline, true)));
    assert!(near(x0, -flat.2) && near(x1, -flat.0), "mirrored {x0} {x1}");
}

#[test]
fn lines_stack_downwards_and_extent_matches() {
    let widest: String = (' '..='~').chain("±×−µΩ°".chars()).collect();
    for text_drawn in widest.chars().map(String::from).chain(["10kΩ ± 1%".to_owned()]) {
        let shown =
            super::text_extent_nm(&text(&text_drawn, 0, HAlign::Left, VAlign::Baseline, false)).unwrap();
        let told = zap_geom::schematic::text_width(&text_drawn, 1_000_000);
        assert!(
            told >= shown.0 && told * 10 <= shown.0 * 13,
            "{text_drawn}: {told}, drawn {}",
            shown.0
        );
    }
    let one = bbox(&draw(text("H", 0, HAlign::Left, VAlign::Baseline, false)));
    let two = bbox(&draw(text("H\nH", 0, HAlign::Left, VAlign::Baseline, false)));
    assert!(near(two.3, one.3) && near(two.1, -1.6), "{two:?}");
    let (w, h) = super::text_extent_nm(&text("R1", 0, HAlign::Left, VAlign::Baseline, false)).unwrap();
    assert!(w > 1_200_000 && w < 2_000_000, "{w}");
    assert!(near(h as f64 / 1e6, 1.0 + 275.0 / 698.0), "{h}");
}

#[test]
fn the_same_text_gives_the_same_triangles_and_unknown_glyphs_draw_a_box() {
    let a = draw(text("R12 10kΩ ±1% µ", 30, HAlign::Center, VAlign::Middle, false));
    let b = draw(text("R12 10kΩ ±1% µ", 30, HAlign::Center, VAlign::Middle, false));
    assert_eq!(a.vertex_bytes(), b.vertex_bytes());
    assert_eq!(a.indices, b.indices);
    assert!(
        !draw(text("\u{10FFFF}", 0, HAlign::Left, VAlign::Baseline, false))
            .indices
            .is_empty()
    );
    assert!(
        draw(text("  ", 0, HAlign::Left, VAlign::Baseline, false))
            .indices
            .is_empty()
    );
}

#[test]
fn italic_text_leans_the_way_it_reads() {
    let italic = |rotation, mirrored| {
        let mut t = text("I", rotation, HAlign::Left, VAlign::Baseline, mirrored);
        let upright = bbox(&draw(t.clone()));
        t.italic = true;
        let g = draw(t);
        (upright, bbox(&g), bbox_of(&g, Kind::Glyph))
    };
    let (upright, leaning, quads) = italic(0, false);
    assert!(
        near(leaning.0, upright.0) && near(leaning.2, upright.2 + crate::SLANT),
        "{leaning:?}"
    );
    assert!(
        near(leaning.1, upright.1) && near(leaning.3, upright.3),
        "as high as before"
    );
    assert!(quads.2 > leaning.2, "small text leans with it: {quads:?}");
    // Mirrored it leans to the left, turned a quarter upwards.
    let (upright, leaning, _) = italic(0, true);
    assert!(
        near(leaning.0, upright.0 - crate::SLANT) && near(leaning.2, upright.2),
        "{leaning:?}"
    );
    let (upright, leaning, _) = italic(90, false);
    assert!(
        near(leaning.3, upright.3 + crate::SLANT) && near(leaning.0, upright.0),
        "{leaning:?}"
    );
}
