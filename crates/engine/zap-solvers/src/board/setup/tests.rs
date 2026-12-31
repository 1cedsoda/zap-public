use zap_geom::layers::fab::JLCPCB_STANDARD_2L;

use super::*;

#[test]
fn no_target_is_the_defaults() {
    let setup = BoardSetup::default();
    assert_eq!(setup.stackup, Stackup::two_layer_fr4());
    assert_eq!(setup.rules, RouteRules::default());
    assert_eq!(setup.footprints.options, Footprints::default().options);
}

#[test]
fn a_target_sets_stackup_rules_and_footprint_options() {
    let p = &JLCPCB_STANDARD_2L;
    let setup = BoardSetup::of(Some(p));
    assert_eq!(setup.stackup, p.stackup());
    assert_eq!(setup.rules, RouteRules::of(p));
    assert_eq!(setup.pour_width, p.min_track);
    assert_eq!(setup.footprints.options.mask, p.mask_expansion);
    assert!(setup.footprints.options.silk_width >= p.min_silk_width);
}
