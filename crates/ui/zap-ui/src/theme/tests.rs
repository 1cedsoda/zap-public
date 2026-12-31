use crate::theme::*;

fn themes() -> Vec<Theme> {
    vec![
        Theme::new(Appearance::Light, Density::Compact),
        Theme::new(Appearance::Dark, Density::Compact),
        Theme::new(Appearance::Light, Density::Comfortable),
    ]
}

#[test]
fn hex_and_css_round_trip() {
    let c = Rgba::hex(0x2563d9);
    assert_eq!((c.r, c.g, c.b, c.a), (0x25, 0x63, 0xd9, 0xff));
    assert_eq!(c.to_css(), "#2563d9");
    assert_eq!(Rgba::from_css("#2563d9"), Some(c));
    assert_eq!(Rgba::from_css("2563d980"), Some(c.alpha(0x80)));
    assert_eq!(Rgba::from_css("#fff"), Some(Rgba::hex(0xffffff)));
    assert_eq!(Rgba::from_css("#ggg"), None);
    assert_eq!(Rgba::from_css("#12345"), None);
    assert_eq!(c.alpha(0x80).to_u32(), 0x2563d980);
}

#[test]
fn blending_is_exact_at_the_ends() {
    let a = Rgba::hex(0x000000);
    let b = Rgba::hex(0xffffff);
    assert_eq!(a.mix(b, 0), a);
    assert_eq!(a.mix(b, 255), b);
    assert_eq!(b.alpha(0).over(a), a);
    assert_eq!(b.over(a), b);
    assert_eq!(b.alpha(0x80).over(a), Rgba::hex(0x808080));
}

#[test]
fn contrast_matches_wcag_reference_values() {
    let black = Rgba::hex(0x000000);
    let white = Rgba::hex(0xffffff);
    assert!((contrast_ratio(black, white) - 21.0).abs() < 1e-9);
    assert!((contrast_ratio(white, white) - 1.0).abs() < 1e-9);
    // #777 on white is the classic 4.48:1.
    assert!((contrast_ratio(Rgba::hex(0x777777), white) - 4.48).abs() < 0.01);
}

#[test]
fn text_meets_wcag_aa_on_every_surface() {
    for theme in themes() {
        let c = theme.colors;
        for (name, bg) in [
            ("background", c.background),
            ("surface", c.surface),
            ("sunken", c.sunken),
            ("elevated", c.elevated),
        ] {
            for (text_name, fg) in [
                ("text", c.text),
                ("text_muted", c.text_muted),
                ("accent_text", c.accent_text),
            ] {
                let ratio = contrast_ratio(fg, bg);
                assert!(
                    ratio >= 4.5,
                    "{:?}: {text_name} on {name} is {ratio:.2}",
                    theme.appearance
                );
            }
            for severity in Severity::ALL {
                let fg = theme.severity(severity).fg;
                let ratio = contrast_ratio(fg, bg);
                assert!(
                    ratio >= 4.5,
                    "{:?}: {severity:?} on {name} is {ratio:.2}",
                    theme.appearance
                );
            }
        }
        assert!(
            contrast_ratio(c.text_on_accent, c.accent) >= 4.5,
            "{:?}: text on accent",
            theme.appearance
        );
        assert!(
            contrast_ratio(c.text, c.selection) >= 4.5,
            "{:?}: text on selection",
            theme.appearance
        );
        for severity in Severity::ALL {
            let s = theme.severity(severity);
            assert!(
                contrast_ratio(s.fg, s.bg) >= 4.5,
                "{:?}: {severity:?} on its badge",
                theme.appearance
            );
        }
        // The focus ring is a non-text indicator: 3:1 against the surfaces it sits on.
        for bg in [c.surface, c.sunken, c.elevated] {
            assert!(
                contrast_ratio(c.focus_ring, bg) >= 3.0,
                "{:?}: focus ring",
                theme.appearance
            );
        }
    }
}

#[test]
fn net_colours_are_distinct_and_readable_on_the_canvas() {
    for appearance in [Appearance::Light, Appearance::Dark] {
        let eda = EdaPalette::of(appearance);
        let mut seen = eda.nets.to_vec();
        seen.sort();
        seen.dedup();
        assert_eq!(seen.len(), eda.nets.len());
        assert_eq!(eda.net(0), eda.net(eda.nets.len()));
        for net in eda.nets {
            let ratio = contrast_ratio(net, eda.schematic.canvas);
            assert!(
                ratio >= 3.0,
                "{appearance:?}: net {} on the schematic is {ratio:.2}",
                net.to_css()
            );
        }
        for layer in [
            eda.layers.copper_top,
            eda.layers.copper_bottom,
            eda.layers.silkscreen_top,
        ] {
            assert!(contrast_ratio(layer, eda.layers.canvas) >= 3.0);
        }
    }
}

#[test]
fn density_scales_controls() {
    let compact = Metrics::of(Density::Compact);
    let comfortable = Metrics::of(Density::Comfortable);
    assert!(compact.control_height < comfortable.control_height);
    assert!(compact.row_height < comfortable.row_height);
    assert!(compact.row_height <= compact.control_height);
}

#[test]
fn appearance_names_round_trip() {
    for a in [Appearance::Light, Appearance::Dark] {
        assert_eq!(Appearance::from_name(a.name()), Some(a));
        assert_eq!(a.toggled().toggled(), a);
    }
    assert_eq!(Appearance::from_name("sepia"), None);
}

#[test]
fn code_colours_are_readable_and_cover_the_names() {
    use crate::theme::CodeColors;
    use zap_syntax::highlight::Class;
    for appearance in [Appearance::Light, Appearance::Dark] {
        let (colors, code) = (Colors::of(appearance), CodeColors::of(appearance));
        for class in Class::ALL {
            let Some(fg) = code.class(class.name()) else {
                assert!(
                    matches!(class, Class::Operator | Class::Instance | Class::Variable),
                    "{class:?} has no colour"
                );
                continue;
            };
            let ratio = contrast_ratio(fg, colors.surface);
            assert!(ratio >= 4.5, "{appearance:?} {class:?}: {ratio:.2}");
        }
        let kinds = ["module", "component", "net", "meaning", "fact", "parameter"];
        let distinct: std::collections::BTreeSet<String> =
            kinds.iter().map(|k| format!("{:?}", code.class(k))).collect();
        assert_eq!(distinct.len(), kinds.len());
    }
}
