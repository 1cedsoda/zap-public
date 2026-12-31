use zap_base::color::Rgba;

use super::{LIGHT_BACKGROUND, Mode, Theme, hsl, rgb};

/// Colors of the light palette (`zap_scene::schematic`).
const INK: Rgba = Rgba::opaque(33, 37, 41);
const PART_FILL: Rgba = Rgba::opaque(255, 249, 219);
const BLOCK: Rgba = Rgba::opaque(106, 113, 122);
const GRID: Rgba = Rgba::opaque(186, 192, 201);

#[test]
fn hsl_round_trips_the_palette() {
    for c in [INK, LIGHT_BACKGROUND, PART_FILL, BLOCK, GRID] {
        let (h, s, l) = hsl(c);
        let (r, g, b) = rgb(h, s, l);
        assert!((i16::from(r) - i16::from(c.r)).abs() <= 1, "{c:?}");
        assert!((i16::from(g) - i16::from(c.g)).abs() <= 1, "{c:?}");
        assert!((i16::from(b) - i16::from(c.b)).abs() <= 1, "{c:?}");
    }
}

#[test]
fn the_light_theme_keeps_the_palette() {
    let t = Theme::default();
    for c in [INK, PART_FILL, LIGHT_BACKGROUND.with_alpha(100)] {
        assert_eq!(t.color(c), c);
    }
}

#[test]
fn a_dark_theme_turns_lightness_and_keeps_alpha() {
    let t = Theme::dark();
    assert_eq!(
        t.color(LIGHT_BACKGROUND.with_alpha(215)),
        t.background().with_alpha(215)
    );
    let ink = t.color(INK);
    assert!(hsl(ink).2 > 0.8, "ink {ink:?}");
    let fill = t.color(PART_FILL);
    assert!(hsl(fill).2 < 0.25, "fill {fill:?}");
}

#[test]
fn a_backdrop_matches_any_background() {
    let bg = Rgba::opaque(40, 44, 60);
    let t = Theme {
        mode: Mode::Dark,
        background: Some(bg),
    };
    assert_eq!(t.color(LIGHT_BACKGROUND), bg);
    assert_eq!(t.background(), bg);
}
