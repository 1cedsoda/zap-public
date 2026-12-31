use ttf_parser::GlyphId;

use super::{Atlas, LEVELS, Lookup, MARGIN, WIDTH, rasterize};
use crate::render::text::{cap_height, face};

#[test]
fn coverage_is_the_exact_share_of_each_texel() {
    // A box from (0.5, 0.25) to (2.5, 2.0), y up, in a 4 x 3 raster whose top is y = 3.
    let corners = [(0.5, 0.25), (2.5, 0.25), (2.5, 2.0), (0.5, 2.0)];
    let mut lines: Vec<_> = (0..4).map(|i| [corners[i], corners[(i + 1) % 4]]).collect();
    let expected = [[0, 0, 0, 0], [128, 255, 128, 0], [96, 191, 96, 0]];
    assert_eq!(rasterize(&lines, (0.0, 3.0), 4, 3), expected.concat());
    // The winding does not matter.
    lines.iter_mut().for_each(|l| l.swap(0, 1));
    assert_eq!(rasterize(&lines, (0.0, 3.0), 4, 3), expected.concat());
}

#[test]
fn a_flat_triangle_covers_its_area() {
    // Lines that cross many texels of a row.
    let corners = [(0.0, 0.0), (10.0, 0.0), (3.0, 1.5)];
    let lines: Vec<_> = (0..3).map(|i| [corners[i], corners[(i + 1) % 3]]).collect();
    let sum: f64 = rasterize(&lines, (0.0, 2.0), 10, 2)
        .iter()
        .map(|c| f64::from(*c) / 255.0)
        .sum();
    assert!((sum - 7.5).abs() < 0.05, "{sum}");
}

#[test]
fn glyphs_get_cells_of_their_own_that_stay_where_they_are() {
    let face = face().unwrap();
    let mut atlas = Atlas::default();
    let cap = cap_height(face);
    let cells: Vec<_> = ('!'..='~')
        .map(|c| match atlas.glyph(face, cap, face.glyph_index(c).unwrap()) {
            Lookup::Cell(cell) => cell,
            other => panic!("{c}: {other:?}"),
        })
        .collect();
    assert!(atlas.take_changed());
    for (i, a) in cells.iter().enumerate() {
        for b in &cells[i + 1..] {
            let apart = a.texel[2] <= b.texel[0]
                || b.texel[2] <= a.texel[0]
                || a.texel[1] <= b.texel[3]
                || b.texel[1] <= a.texel[3];
            assert!(apart, "{a:?} {b:?}");
        }
    }
    let again = atlas.glyph(face, cap, face.glyph_index('!').unwrap());
    assert_eq!(again, Lookup::Cell(cells[0]));
    assert!(!atlas.take_changed());
    let space = atlas.glyph(face, cap, face.glyph_index(' ').unwrap());
    assert_eq!(space, Lookup::Blank);
}

#[test]
fn copies_halve_and_keep_the_ink() {
    let face = face().unwrap();
    let mut atlas = Atlas::default();
    atlas.glyph(face, cap_height(face), face.glyph_index('W').unwrap());
    let levels = atlas.levels();
    assert_eq!(levels.len() as u32, LEVELS);
    let ink = |i: usize| -> f64 {
        let sum: f64 = levels[i].coverage.iter().map(|c| f64::from(*c)).sum();
        sum * f64::from(1u32 << (2 * i))
    };
    for (i, level) in levels.iter().enumerate() {
        assert_eq!(level.width, WIDTH >> i);
        assert_eq!(level.coverage.len() as u32, level.width * level.height);
        assert!((ink(i) / ink(0) - 1.0).abs() < 0.02, "level {i}");
    }
}

#[test]
fn a_full_atlas_says_so_and_keeps_what_it_has() {
    let face = face().unwrap();
    let cap = cap_height(face);
    let mut atlas = Atlas::default();
    let first = atlas.glyph(face, cap, face.glyph_index('A').unwrap());
    let full = (0..face.number_of_glyphs()).any(|g| atlas.glyph(face, cap, GlyphId(g)) == Lookup::Full);
    assert!(full, "the face has more glyphs than fit");
    assert_eq!(atlas.glyph(face, cap, face.glyph_index('A').unwrap()), first);
    assert_eq!(atlas.levels()[0].height % MARGIN, 0);
}
