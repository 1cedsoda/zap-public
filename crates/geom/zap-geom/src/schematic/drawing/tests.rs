use super::*;

fn drawing(names: &[(&str, &[&str])]) -> Drawing {
    let anchors = names.iter().map(|(name, also)| Anchor {
        name: (*name).to_owned(),
        also: also.iter().map(|n| (*n).to_owned()).collect(),
        at: Point2::ORIGIN,
        edge: Side::Left,
        lead: Nm::ZERO,
    });
    Drawing {
        strokes: Vec::new(),
        anchors: anchors.collect(),
    }
}

fn read(d: &Drawing, pins: &[&str], several: bool) -> Vec<Option<(usize, Option<String>)>> {
    let seats = d.seats(pins, several).pins;
    seats.into_iter().map(|s| s.map(|s| (s.anchor, s.unit))).collect()
}

#[test]
fn a_pin_is_found_by_path_word_and_stem() {
    let d = drawing(&[("inn", &["in_n", "minus"]), ("inp", &["in_p"]), ("vcc", &["vdd"])]);
    let found = read(&d, &["IN_N", "x.in_p", "vdd_a", "other"], false);
    assert_eq!(found, [Some((0, None)), Some((1, None)), Some((2, None)), None]);
}

#[test]
fn units_share_what_only_one_pin_is() {
    let d = drawing(&[("inn", &[]), ("out", &[]), ("vcc", &[])]);
    let pins = ["ch[0].inn", "ch[0].out", "ch[1].inn", "ch[1].out", "pwr.vcc"];
    let seats = d.seats(&pins, true);
    assert_eq!(seats.units(), 2);
    assert!(seats.doubled.is_empty());
    let units: Vec<_> = seats.pins.into_iter().map(|s| s.and_then(|s| s.unit)).collect();
    assert_eq!(units.last(), Some(&None));
    assert_eq!(units[2].as_deref(), Some("ch[1]"));
    let suffixed = read(&d, &["inn_a", "inn_b"], true);
    assert_eq!(
        suffixed,
        [Some((0, Some("a".into()))), Some((0, Some("b".into())))]
    );
}

#[test]
fn two_pins_at_one_anchor_need_units() {
    let d = drawing(&[("gate", &["g"])]);
    assert_eq!(d.seats(&["q1.g", "q2.g"], false).doubled, [1]);
    assert_eq!(d.seats(&["g", "gate"], true).doubled, [1]);
}
