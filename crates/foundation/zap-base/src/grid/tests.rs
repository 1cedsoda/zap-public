use super::*;

#[test]
fn steps_are_read_with_their_unit() {
    assert_eq!(parse_step("2.54mm"), Some(Nm(2_540_000)));
    assert_eq!(parse_step(" 50 mil "), Some(Nm(1_270_000)));
    assert_eq!(parse_step("0.1in"), parse_step("100mil"));
    assert_eq!(parse_step("25um"), Some(Nm(25_000)));
    assert_eq!(parse_step(".5mm"), Some(Nm(500_000)));
    for bad in [
        "", "1", "mm", ".mm", "0mm", "-1mm", "1.2.3mm", "1km", "2000mm", "1e3mm",
    ] {
        assert_eq!(parse_step(bad), None, "{bad}");
    }
}

#[test]
fn lengths_are_written_in_the_unit() {
    assert_eq!(LengthUnit::Mm.format(Nm(2_540_000)), "2.54");
    assert_eq!(LengthUnit::Mil.format(Nm(2_540_000)), "100");
    assert_eq!(LengthUnit::Inch.format(Nm(-2_540_000)), "-0.1");
    assert_eq!(LengthUnit::Mm.format(Nm(-1)), "0");
}

#[test]
fn values_snap_to_the_nearest_step() {
    let step = Nm(1_270_000);
    assert_eq!(snap(Nm(634_999), step), Nm(0));
    assert_eq!(snap(Nm(635_000), step), step);
    assert_eq!(snap(Nm(-635_001), step), Nm(-1_270_000));
    assert_eq!(snap(Nm(3), Nm(5)), Nm(5));
    assert_eq!(snap(Nm(2), Nm(5)), Nm(0));
    assert_eq!(snap(Nm(7), Nm(0)), Nm(7));
}

#[test]
fn a_choice_covers_only_what_it_states() {
    let project = GridChoice {
        snap: Some(Nm(5)),
        unit: Some(LengthUnit::Mil),
        ..GridChoice::default()
    };
    let own = GridChoice {
        snap: Some(Nm(7)),
        ..GridChoice::default()
    };
    let both = own.over(project);
    assert_eq!(
        (both.snap, both.unit, both.step),
        (Some(Nm(7)), Some(LengthUnit::Mil), None)
    );
}
