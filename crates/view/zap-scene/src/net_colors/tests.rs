use std::collections::BTreeSet;

use zap_base::diag::Span;
use zap_model::{ComponentDef, Design, PortType};

use super::*;

const S: Span = Span::DETACHED;

fn p(text: &str) -> Path {
    Path::parse(text).unwrap()
}

/// `u1` with a pin for each of `names`, on a net of its own of this name; a pin without a name is spare.
fn design(names: &[&str]) -> Design {
    let mut d = Design::new();
    let mut ic = ComponentDef::new("Ic").part();
    for i in 0..names.len() {
        ic = ic.port(format!("p{i}"), PortType::Net);
    }
    d.define_component(ic).unwrap();
    d.define_component(ComponentDef::new("Top")).unwrap();
    d.instantiate(Path::root(), "Top", S).unwrap();
    d.instantiate(p("u1"), "Ic", S).unwrap();
    for (i, name) in names.iter().enumerate().filter(|(_, n)| !n.is_empty()) {
        d.declare_net(p(name), PortType::Net, S).unwrap();
        d.connect(p(name), p(&format!("u1.p{i}")), S).unwrap();
    }
    d
}

fn colors(d: &Design, options: &Options) -> NetColors {
    NetColors::of(&DesignNets::new(d), options)
}

#[test]
fn nets_that_meet_at_a_part_get_different_colors() {
    let names = ["n0", "n1", "n2", "n3", "n4", "n5", "n6", "n7", "n8", "n9"];
    let c = colors(&design(&names), &Options::default());
    let distinct: BTreeSet<Rgba> = names.iter().map(|n| c.get(n)).collect();
    assert_eq!(distinct.len(), names.len());
}

#[test]
fn a_spare_pin_moves_no_other_color() {
    // The nets of the spare pins (`u1.p0`) stand before those of `names`.
    let of = |names: &[&str]| {
        let c = colors(&design(names), &Options::default());
        ["v1", "v2", "v3"].map(|n| c.get(n))
    };
    assert_eq!(
        of(&["v1", "v2", "v3"]),
        of(&["", "", "", "", "", "", "v1", "v2", "v3"])
    );
}

#[test]
fn neighbours_of_a_small_part_differ_in_hue() {
    let c = colors(&design(&["a", "b", "c", "d"]), &Options::default());
    let hue = |n: &str| HUES[TRACES.iter().position(|t| *t == c.get(n)).unwrap()];
    let hues: BTreeSet<u8> = ["a", "b", "c", "d"].into_iter().map(hue).collect();
    assert_eq!(hues.len(), 4);
}

#[test]
fn rails_have_fixed_colors_and_a_stated_color_wins() {
    let d = design(&["gnd", "vcc", "sig", "other"]);
    let c = colors(&d, &Options::default());
    assert_eq!(c.get("gnd"), GROUND);
    assert!(SUPPLIES.contains(&c.get("vcc")));
    assert!(TRACES.contains(&c.get("sig")));

    let amber = Rgba::opaque(224, 160, 0);
    let mut options = Options::default();
    options.net_colors.insert("vcc".to_owned(), amber);
    options.labels.insert(p("sig"), LabelKind::Ground);
    let c = colors(&d, &options);
    assert_eq!(c.get("vcc"), amber);
    assert_eq!(c.get("sig"), GROUND);
}

#[test]
fn a_bus_has_one_color() {
    assert_eq!(trace_color("bar.data[0]"), trace_color("bar.data[3]"));
    assert_eq!(trace_color("a[1].b[2]"), trace_color("a[0].b[0]"));
}

/// WCAG relative luminance contrast.
fn contrast(a: Rgba, b: Rgba) -> f64 {
    let luminance = |c: Rgba| {
        let f = |v: u8| {
            let v = f64::from(v) / 255.0;
            if v <= 0.04045 {
                v / 12.92
            } else {
                zap_base::num::math::pow((v + 0.055) / 1.055, 2.4)
            }
        };
        0.2126 * f(c.r) + 0.7152 * f(c.g) + 0.0722 * f(c.b)
    };
    let (x, y) = (luminance(a) + 0.05, luminance(b) + 0.05);
    if x > y { x / y } else { y / x }
}

#[test]
fn every_color_stands_out_on_a_sheet_and_on_the_board() {
    for color in TRACES.into_iter().chain(SUPPLIES).chain([GROUND]) {
        let sheet = contrast(color, zap_model::schematic::LIGHT_BACKGROUND);
        assert!(sheet >= 3.0, "{color:?} on a sheet: {sheet}");
        let board = contrast(NetColors::on_board(color), crate::board::BACKGROUND);
        assert!(board >= 3.0, "{color:?} on the board: {board}");
    }
}

#[test]
fn fading_goes_from_the_color_to_the_background() {
    let (c, b) = (Rgba::new(200, 0, 10, 90), Rgba::opaque(0, 100, 10));
    assert_eq!(faded(c, b, 0), c);
    assert_eq!(faded(c, b, 255), b.with_alpha(90));
}
